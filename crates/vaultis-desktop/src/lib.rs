//! vaultis (desktop) — the graphical (egui) app for the offline, two-password
//! encrypted **estate vault**.
//!
//! All of the vault logic — data model, file format, crypto, and the
//! [`vault::OpenVault`] API — lives in the headless [`vaultis_core`] crate.
//! This crate is the desktop *shell* on top of it: the `gui` front-end and the
//! `vaultis-gui` binary that launches it (a Windows GUI-subsystem build).
//!
//! The core modules are re-exported here so the binary's `vaultis::<mod>` import
//! paths and the front-end's in-crate `crate::<mod>` paths keep resolving unchanged
//! after the workspace split.
#![forbid(unsafe_code)]

// Re-export the headless core so existing `vaultis::crypto`, `vaultis::vault`,
// `crate::records`, … paths in the binary and front-end resolve unchanged.
pub use vaultis_core::{crypto, csv, fault, merge, password, records, storage, types, vault};

pub mod gui; // graphical front-end
pub mod gui_help; // the GUI's built-in manual (content + the help browser)
pub mod launch; // vault-path/flag resolution for the binary and the lock screen
pub mod single_instance; // GUI single-instance guard (raises the egui window)

// Shared plumbing, split by concern. The modules are private and their items are
// re-exported at the crate root at their original visibility, so the
// `crate::read_prefs_obj` / `vaultis::dest_inside` style paths used across the
// front-end and tests resolve unchanged.
mod clipboard; // secret/plain clipboard copies + the auto-clear rule
mod export_dir; // export-directory validation + "inside the vault?" check
mod prefs; // the per-root prefs.json file and its typed preferences

pub(crate) use clipboard::*;
pub use export_dir::*;
pub(crate) use prefs::*;

/// Format a Summary-tab amount as a grouped, whole-unit currency string for the GUI:
/// `1_234_567.8 -> "$1,234,568"`, `-2500.0 -> "-$2,500"`,
/// `0.0 -> "$0"`. The summary is an approximation, so cents are rounded away for legibility.
pub(crate) fn fmt_money(v: f64) -> String {
    // A non-finite total can reach here even though `parse_approx_value` rejects a non-finite
    // FIELD: the Summary sums many finite values, and two near-`f64::MAX` entries add to +inf.
    // `f64 as u64` saturates, so inf would render as the literal `$18,446,744,073,709,551,615`
    // and NaN as `$0` — a made-up figure presented as a real one in a financial view. Say
    // "out of range" instead.
    if !v.is_finite() {
        return "$—".to_string();
    }
    let rounded = v.abs().round() as u64;
    // Take the sign from the ROUNDED magnitude, not the raw float, so a value that rounds to 0
    // never shows "-$0". A tiny negative residue is realistic on the Summary's Net column —
    // assets minus an equal liability leaves e.g. -1e-17 from f64 subtraction.
    let neg = v < 0.0 && rounded != 0;
    let digits = rounded.to_string();
    let bytes = digits.as_bytes();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3 + 2);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(*b as char);
    }
    if neg {
        format!("-${grouped}")
    } else {
        format!("${grouped}")
    }
}

/// The Argon2id cost a NEW vault is created with: the built-in default (64 MiB, 3 passes,
/// 1 lane, applied twice by the two-password chain) unless overridden by
/// `VAULTIS_KDF_MCOST_MIB` / `VAULTIS_KDF_TCOST`.
///
/// # Why this knob exists
///
/// Against a "harvest now, decrypt later" adversary — someone who copies the encrypted
/// vault today and waits — the cipher is not the weak point. There is no public-key
/// cryptography anywhere in vaultis, so Shor's algorithm has nothing to attack, and the
/// key is a full 256 bits, which leaves ~128-bit security under Grover. What an attacker
/// actually does is **guess the two passwords**, and the only two things standing in the
/// way are their entropy and the per-guess cost set here. Password entropy dominates; this
/// is the second lever, and it was previously not reachable at all — every create site
/// hardcoded the default even though the on-disk format has always supported up to
/// `MAX_M_COST` (512 MiB) and `MAX_T_COST` (16).
///
/// # Read this before raising it
///
/// The cost is baked into the vault at creation and paid on **every open, forever, on
/// every device**. Raise it to 512 MiB and an unlock needs half a gigabyte of memory —
/// which a phone may simply refuse, leaving the vault openable only on the desktop. For an
/// estate vault, "my executor cannot open it" is a far more likely catastrophe than "a
/// quantum computer read it in 2050". Prefer longer passwords first: entropy is free at
/// open time, and this is not.
///
/// Invalid or out-of-range values fall back to the default with a warning rather than
/// failing the create — the bound is `KdfParams::validate`, the same gate the reader uses,
/// so this can never write a vault the reader would refuse.
///
/// The variables are read once, when the app starts ([`KdfRequest::from_env`]); a process's
/// environment does not change under it, and holding the request as a value is what lets
/// the tests drive it without mutating the environment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KdfRequest {
    /// `VAULTIS_KDF_MCOST_MIB`, unparsed.
    pub mib: Option<String>,
    /// `VAULTIS_KDF_TCOST`, unparsed.
    pub t_cost: Option<String>,
}

impl KdfRequest {
    pub fn from_env() -> Self {
        KdfRequest { mib: std::env::var("VAULTIS_KDF_MCOST_MIB").ok(), t_cost: std::env::var("VAULTIS_KDF_TCOST").ok() }
    }

    /// The cost to create with, and what the user should be told about it: `None` when
    /// neither variable is set. The same text also goes to stderr, for a terminal launch;
    /// the app shows it in the status line, because a Windows GUI-subsystem program has no
    /// console to print to.
    pub fn resolve(&self) -> (vaultis_core::crypto::KdfParams, Option<String>) {
        use vaultis_core::crypto::KdfParams;
        let default = KdfParams::default();
        if self.mib.is_none() && self.t_cost.is_none() {
            return (default, None);
        }
        let mut said: Vec<String> = Vec::new();
        let mut say = |level: &str, msg: String| {
            eprintln!("{level}: {msg}");
            said.push(msg);
        };

        let mut parse = |v: &Option<String>, name: &str, fallback: u32| -> u32 {
            match v {
                None => fallback,
                Some(s) => match s.trim().parse::<u32>() {
                    Ok(n) => n,
                    Err(_) => {
                        say("warning", format!("{name}={s:?} is not a number; using {fallback}."));
                        fallback
                    }
                },
            }
        };
        // `MiB` in the variable name because m_cost is in KiB — an easy factor-of-1024 trap.
        let m_cost_mib = parse(&self.mib, "VAULTIS_KDF_MCOST_MIB", default.m_cost / 1024);
        let t_cost = parse(&self.t_cost, "VAULTIS_KDF_TCOST", default.t_cost);
        let candidate = KdfParams {
            // Saturating: a silly MiB value must not wrap into a *weak* KiB cost. Anything
            // out of range is caught by validate() below anyway.
            m_cost: m_cost_mib.saturating_mul(1024),
            t_cost,
            p_cost: default.p_cost,
        };

        // An unparseable value falls back per-field, which can land exactly on the default;
        // announcing that as "non-default" would be simply untrue. Say nothing more then.
        let params = if candidate.m_cost == default.m_cost && candidate.t_cost == default.t_cost {
            default
        } else {
            match candidate.validate() {
                Ok(()) => {
                    say(
                        "note",
                        format!(
                            "this vault uses a non-default KDF cost ({} MiB, {} passes). Every \
                             future open — on every device, including phones — must pay it.",
                            candidate.m_cost / 1024,
                            candidate.t_cost
                        ),
                    );
                    candidate
                }
                Err(_) => {
                    say(
                        "warning",
                        format!(
                            "the requested KDF cost ({} MiB, {} passes) is outside the accepted \
                             range ({}–{} MiB, 1–{} passes); using the default ({} MiB, {} passes).",
                            candidate.m_cost / 1024,
                            candidate.t_cost,
                            KdfParams::MIN_M_COST.div_ceil(1024),
                            KdfParams::MAX_M_COST / 1024,
                            KdfParams::MAX_T_COST,
                            default.m_cost / 1024,
                            default.t_cost,
                        ),
                    );
                    default
                }
            }
        };
        (params, if said.is_empty() { None } else { Some(said.join(" ")) })
    }
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;

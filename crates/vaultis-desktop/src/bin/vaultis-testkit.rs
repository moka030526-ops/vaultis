//! Test-only helper process for the subprocess tests. Never shipped: the
//! `required-features = ["fault-injection"]` in Cargo.toml keeps it out of every build
//! without that feature, release builds included.
//!
//! * `crashop <scenario> <DIR>` runs one real vault operation, so `tests/crash_recovery.rs`
//!   and `tests/dmflakey_powerloss.sh` can abort it at a chosen commit step through
//!   `PMVAULT_CRASH_AT` (the fault points in the core).
//! * `holdlock <DIR>` holds the single-writer lock from a genuine second process, for
//!   `tests/lock_cross_process.rs`.
//!
//! The vaults it touches use the tests' fixed passwords.
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use vaultis::launch::vault_file;
use vaultis::vault::{self, OpenVault};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("crashop") => crashop(&args),
        Some("holdlock") => holdlock(&args),
        _ => Err(anyhow::anyhow!("usage: vaultis-testkit crashop <scenario> <DIR> | holdlock <DIR>")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vaultis-testkit: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// `holdlock <DIR>`: opens `DIR`'s vault read-WRITE — acquiring the OS advisory
/// single-writer lock for this process's lifetime — prints `LOCKED`, then blocks until
/// stdin reaches EOF before dropping the handle (releasing the lock). Lets
/// `tests/lock_cross_process.rs` hold the lock from a genuine second OS process. `pos` is
/// `["holdlock", <DIR>]`; the test's fixed `a`/`b` passwords are used.
fn holdlock(pos: &[String]) -> anyhow::Result<()> {
    use std::io::{BufRead, Write};
    let dir = pos.get(1).cloned().ok_or_else(|| anyhow::anyhow!("holdlock: missing DIR"))?;
    // Open writable: this acquires the single-writer lock and holds it via `_held`.
    let _held = OpenVault::open(vault_file(&dir), b"a", b"b")?;
    let mut out = std::io::stdout();
    writeln!(out, "LOCKED")?;
    out.flush()?;
    // Block until the parent closes our stdin (EOF); then `_held` drops and unlocks.
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    Ok(())
}

/// `crashop <scenario> <DIR>`: runs a real vault operation in this process so the
/// crash-recovery tests can abort it at a chosen commit step via `PMVAULT_CRASH_AT`
/// (handled by the fault points in storage/vault). `pos` is
/// `["crashop", <scenario>, <DIR>]`.
fn crashop(pos: &[String]) -> anyhow::Result<()> {
    use vaultis::records;
    let scenario = pos.get(1).map(String::as_str).unwrap_or("");
    let dir = pos.get(2).cloned().ok_or_else(|| anyhow::anyhow!("crashop: missing DIR"))?;
    let path = vault_file(&dir);
    let src = PathBuf::from(&dir).join("crashop_src.bin");
    // ~40 KB doc bodies + the 64 KiB volume floor (the smallest cap set_volume_max_size
    // allows — sub-floor values clamp up to it) so two documents can't share one partition:
    // each lands in a SEPARATE partition and the crash tests exercise new-volume creation,
    // not just appends to an existing volume. Distinct first bytes identify each doc.
    let body = |marker: u8| vec![marker; 40_000];
    match scenario {
        // Create a vault (fast KDF), shrink the volume cap, and add one committed,
        // record-referenced document (doc-one == 0xA1 x40_000) in partition 0.
        // `setup_redundant` also enables in-place redundancy (depth 2), so the §12.8
        // mirror + generation-ring writes run.
        "setup" | "setup_redundant" => {
            let params = vaultis::crypto::KdfParams { m_cost: 256, t_cost: 1, p_cost: 1 };
            let mut v = OpenVault::create(path, b"a", b"b", params)?;
            v.set_volume_max_size(64 * 1024)?;
            if scenario == "setup_redundant" {
                v.set_redundancy(2)?;
            }
            std::fs::write(&src, body(0xA1))?;
            let id = v.add_document("/w", "d1.txt", &src)?;
            let mut tw = records::TrustWill::new()?;
            tw.file = Some(id);
            records::upsert(&mut v.vault.trust_wills, tw);
            v.save()?;
        }
        // Add a second document (0xB2 x40_000) — rolls into a NEW partition (vol.1)
        // given the 64 KiB floor — link it + save. Crash points put.*/vault.* fire.
        // `redundant_save` is the same save on a redundancy-enabled vault: the
        // redundancy.* crash points (rotate/bak/mirror) fire AFTER the authoritative
        // primary commit, so an abort there must still leave an openable vault with both
        // committed docs intact.
        "adddoc" | "redundant_save" => {
            let mut v = OpenVault::open(path, b"a", b"b")?;
            std::fs::write(&src, body(0xB2))?;
            let id = v.add_document("/w", "d2.txt", &src)?;
            let mut tw = records::TrustWill::new()?;
            tw.file = Some(id);
            records::upsert(&mut v.vault.trust_wills, tw);
            v.save()?;
        }
        // Rotate the passwords (a -> c). Crash points rekey.* fire mid roll-forward.
        "rekey" => {
            let mut v = OpenVault::open(path, b"a", b"b")?;
            v.change_password(b"c", b"d")?;
        }
        // Compact (volume re-pack + drop all history). Like rekey it stages a full
        // rewrite and swaps it in, so the SAME rekey.* crash points fire mid-commit;
        // recovery must roll forward to the compacted tree with both docs intact.
        "compact" => {
            let mut v = OpenVault::open(path, b"a", b"b")?;
            let opts = vault::CompactOptions { volume: true, json: true, history_cutoff: None, drop_all_history: true };
            v.compact(&opts)?;
        }
        // Just open under the NEW passwords — triggers recover_pending_rekey, so a
        // crash point can abort recovery itself (testing idempotent re-recovery).
        "open" => {
            let _ = OpenVault::open(path, b"c", b"d")?;
        }
        // A writable open under a/b of a vault an older release last wrote: the core must
        // finish its pre-upgrade safety copy before writing anything, so a crash point
        // inside the copy (`safety.copied`, `safety.committing`) aborts it mid-backup.
        "upgrade-open" => {
            let _ = OpenVault::open(path, b"a", b"b")?;
        }
        // Recovery check (used by the dm-flakey power-loss harness): the vault must
        // open and the committed, record-referenced document (doc-one) must be intact.
        // A crashed password change may have rolled FORWARD (a/b -> c/d) or been
        // DISCARDED (still a/b), and either outcome is a valid recovery — so accept
        // whichever password pair opens it. A wrong pair fails the AEAD (it cannot
        // open an a/b vault with c/d), so there is no false acceptance. Exits non-zero
        // if NEITHER pair opens (real corruption) or the document is lost/mismatched.
        "verify" => {
            let v = OpenVault::open(path.clone(), b"a", b"b")
                .or_else(|_| OpenVault::open(path, b"c", b"d"))
                .map_err(|e| anyhow::anyhow!("verify: vault did not open under a/b or c/d: {e}"))?;
            let tw = v
                .vault
                .trust_wills
                .iter()
                .find(|t| t.file.is_some())
                .ok_or_else(|| anyhow::anyhow!("verify: no record-referenced document found"))?;
            let id = tw.file.clone().expect("file present");
            let got = v.read_document(&id)?;
            if got[..] != body(0xA1)[..] {
                anyhow::bail!("verify: recovered document does not match the committed doc-one");
            }
            eprintln!("verify: OK — vault opened and the committed document is intact");
        }
        // --- Cross-vault merge crash-safety ---------------------------------
        // Build a CURRENT vault (a/b) holding an OLDER record "shared" referencing
        // doc-one (0xA1), and a SOURCE vault (s/t) under <DIR>/__merge_src holding a
        // NEWER "shared" (same id) referencing a fresh doc-two (0xB2). A merge then
        // pulls the newer record + copies doc-two. The 64 KiB volume floor forces the
        // copied blob into its own partition (exercises new-volume creation on copy).
        // `setup_merge_redundant` gives the CURRENT vault in-place redundancy (depth 2), so
        // the merge's final save runs the §12.8 mirror + generation-ring writes —
        // exercising the redundancy.* crash points (which fire AFTER the primary commit).
        "setup_merge" | "setup_merge_redundant" => {
            let params = vaultis::crypto::KdfParams { m_cost: 256, t_cost: 1, p_cost: 1 };
            // CURRENT: older shared record, references doc-one.
            let mut v = OpenVault::create(path.clone(), b"a", b"b", params)?;
            v.set_volume_max_size(64 * 1024)?;
            if scenario == "setup_merge_redundant" {
                v.set_redundancy(2)?;
            }
            std::fs::write(&src, body(0xA1))?;
            let id1 = v.add_document("/w", "d1.txt", &src)?;
            let mut tw = records::TrustWill::new()?;
            tw.id = "shared".into();
            tw.updated_at = 1000; // OLDER — pushed directly so upsert can't restamp it to now
            tw.file = Some(id1);
            v.vault.trust_wills.push(tw);
            v.save()?;
            // SOURCE: newer shared record (same id), references doc-two.
            let src_dir = PathBuf::from(&dir).join("__merge_src");
            std::fs::create_dir_all(&src_dir)?;
            let mut s = OpenVault::create(src_dir.join("vault.pmv"), b"s", b"t", params)?;
            s.set_volume_max_size(64 * 1024)?;
            std::fs::write(&src, body(0xB2))?;
            let id2 = s.add_document("/w", "d2.txt", &src)?;
            let mut tw2 = records::TrustWill::new()?;
            tw2.id = "shared".into();
            tw2.updated_at = 2000; // NEWER
            tw2.file = Some(id2);
            s.vault.trust_wills.push(tw2);
            s.save()?;
        }
        // Open CURRENT writable + SOURCE read-only and apply the merge. The blob-copy
        // (put.*) and final save (vault.*/redundancy.*) crash points fire mid-apply.
        "merge" => {
            let src_dir = PathBuf::from(&dir).join("__merge_src");
            let mut v = OpenVault::open(path, b"a", b"b")?;
            let source = OpenVault::open_read_only(src_dir.join("vault.pmv"), b"s", b"t")?;
            v.apply_merge_from(&source)?;
        }
        // Recovery check for the merge: CURRENT must open under a/b, and the "shared"
        // record's referenced document must be CONSISTENT with the record — either the
        // merge fully took (updated_at 2000 ⇒ doc-two) or it did not (updated_at 1000 ⇒
        // doc-one), never a half state. OpenVault::open already enforces referenced⊆stored.
        "verify_merge" => {
            let v = OpenVault::open(path, b"a", b"b")
                .map_err(|e| anyhow::anyhow!("verify_merge: current vault did not open: {e}"))?;
            let tw = v
                .vault
                .trust_wills
                .iter()
                .find(|t| t.id == "shared")
                .ok_or_else(|| anyhow::anyhow!("verify_merge: 'shared' record missing"))?;
            let id = tw.file.clone().ok_or_else(|| anyhow::anyhow!("verify_merge: 'shared' has no doc"))?;
            let got = v.read_document(&id)?;
            let merged = tw.updated_at == 2000;
            let expect = if merged { body(0xB2) } else { body(0xA1) };
            if got[..] != expect[..] {
                anyhow::bail!("verify_merge: doc mismatch for the recovered state (merged={merged})");
            }
            eprintln!("verify_merge: OK — consistent (merged={merged})");
        }
        other => anyhow::bail!("crashop: unknown scenario {other:?}"),
    }
    Ok(())
}

//! The estate-vault data model: the five record types behind the UI tabs, the
//! encrypted-volume manifest, and the [`Vault`] that owns them all.
//!
//! Every record carries an `id`, `created_at`/`updated_at` timestamps, and an
//! append-only `history` of timestamped [`Change`]s (req: trace history). The
//! shared insert/edit/diff logic lives in the [`Record`] trait + the generic
//! [`upsert`]/[`remove`] helpers, so each type only describes its own fields and
//! field-level diff. All types wipe their contents on drop (they hold secrets
//! such as passwords).

use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::crypto::{self, CryptoError};

// Helpers over the records, split by topic. Each submodule's items are glob re-exported
// here, so public items stay reachable at `records::<name>` exactly as before, while
// crate-internal helpers keep their narrower visibility.
mod dates; // calendar arithmetic on unix timestamps
mod doc_paths; // document storage locations + filename rules
mod grouping; // account facets, account/asset trees, asset <-> account links
mod history; // per-record change history
mod search; // substring + "sounds like" search
mod summary; // value buckets, owner summary, Zakat totals
mod versions; // earlier usernames and passwords, with their dates

pub use dates::*;
pub use doc_paths::*;
pub use grouping::*;
pub use history::*;
pub use search::*;
pub use summary::*;
pub use versions::*;

/// Unix-seconds "now" (0 if the clock is before the epoch).
pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Validate an Asset/Liability for the summary: it must have an owner and a NUMERIC
/// approximate value, so every entry lands in a row and contributes a real number. Returns
/// `Some(message)` describing the first problem, or `None` if valid.
pub fn asset_validation_error(a: &AssetLiability) -> Option<String> {
    if a.owner.trim().is_empty() {
        return Some("Owner is required.".to_string());
    }
    if parse_approx_value(&a.approx_value).is_none() {
        return Some("Approximate value must be a number (e.g. 1500, 12,000.50, or 250k).".to_string());
    }
    None
}

/// A random 128-bit hex id, used for records and volume blobs.
pub fn random_id() -> Result<String, CryptoError> {
    let bytes = crypto::random_bytes::<16>()?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Shared behaviour for the five record types so insert/edit/history is generic.
pub trait Record: Clone {
    fn id(&self) -> &str;
    fn created_at(&self) -> i64;
    /// Last-modified unix-seconds timestamp — the recency key the cross-vault merge
    /// compares (a source record is "more recent" iff its `updated_at` is greater).
    fn updated_at(&self) -> i64;
    fn set_created_at(&mut self, at: i64);
    fn set_updated_at(&mut self, at: i64);
    fn history_mut(&mut self) -> &mut Vec<Change>;
    /// Field-level diff describing the change from `self` to `new`.
    fn diff(&self, new: &Self, at: i64) -> Vec<Change>;
    /// Short label for list display.
    fn label(&self) -> String;
    /// Left/right-trim every free-text field in place (including secrets such as
    /// passwords, per the project policy). Returns `true` if any field changed.
    /// Bookkeeping fields (id/timestamps/history), booleans, volume file ids, and
    /// record-link id lists (`linked_accounts`) are left untouched. Applied on
    /// every save and by the bulk [`trim_all_records`].
    fn trim_fields(&mut self) -> bool;
    /// The record's usernames and passwords, which keep their earlier values (by default,
    /// the record has none).
    fn slots(&mut self) -> Vec<Slot<'_>> {
        Vec::new()
    }
}

/// Left/right-trim each string in place, zeroizing the old buffer before replacing
/// it so a trimmed secret is never stranded in freed heap (a plain `*f = ...` would
/// deallocate the old `String` without wiping it). Returns whether anything changed.
/// Shared by every record's [`Record::trim_fields`].
fn trim_strings_in_place(fields: &mut [&mut String]) -> bool {
    let mut changed = false;
    for f in fields {
        // `trim()` only strips leading/trailing whitespace, so the value changed iff the
        // trimmed length differs — checked WITHOUT allocating. The previous code always
        // built `f.trim().to_string()` and, on the common already-trimmed path, dropped
        // that plain (non-zeroized) `String` copy of the secret, stranding a plaintext
        // password in freed heap (contradicting this fn's own contract). Allocate only on
        // a real change, and MOVE the new buffer into the field so no transient copy is
        // left unwiped (the live value is wiped later by the record's ZeroizeOnDrop).
        if f.trim().len() != f.len() {
            let new = f.trim().to_string();
            f.zeroize();
            **f = new;
            changed = true;
        }
    }
    changed
}

/// Insert `rec` or, if a record with the same id exists, replace it — appending
/// the field-level diff to history and preserving the original creation time.
pub fn upsert<R: Record>(list: &mut Vec<R>, mut rec: R) {
    let now = unix_now();
    rec.set_updated_at(now);
    rec.slots().iter_mut().for_each(|s| s.settle(now));
    match list.iter().position(|e| e.id() == rec.id()) {
        // Existing record at index `i`: this is an edit.
        Some(i) => {
            let changes = list[i].diff(&rec, now);
            rec.set_created_at(list[i].created_at()); // keep original creation time
            // MOVE the old history out (`std::mem::take` leaves an empty Vec in its
            // place) rather than cloning it: the clone duplicated every prior `Change`,
            // including cleartext old/new password values, and was O(n²) over a growing
            // history. Append the new diffs and install on the replacement record.
            let mut history = std::mem::take(list[i].history_mut());
            history.extend(changes); // old history + the new diffs
            *rec.history_mut() = history;
            list[i] = rec; // replace the slot (the old record is dropped & wiped)
        }
        // No match: this is a fresh insert.
        None => {
            let label = rec.label();
            rec.history_mut().push(Change::new("created", label));
            list.push(rec);
        }
    }
}

/// Remove a record by id, logging a timestamped deletion in `audit`.
pub fn remove<R: Record>(list: &mut Vec<R>, id: &str, audit: &mut Vec<Change>, kind: &str) -> bool {
    match list.iter().position(|e| e.id() == id) {
        Some(i) => {
            let label = list[i].label();
            list.remove(i);
            audit.push(Change::new("deleted", format!("{kind}: {label}")));
            true
        }
        None => false,
    }
}

// --- The record types --------------------------------------------------------
// Each struct below is one record kind; `ZeroizeOnDrop` wipes every field, secrets
// included, when it is dropped.

/// Tab 0 — an URGENT free-text note. The first tab so the most time-critical
/// things an executor must know (whom to call, where the safe key is, an in-flight
/// crisis) are the first thing seen on unlock. Same shape as [`Instruction`]
/// (title + free-text body) — a separate, prominent collection, not a subtype.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Zeroize, ZeroizeOnDrop)]
pub struct Urgent {
    pub id: String,
    pub title: String,
    pub description: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub history: Vec<Change>, // append-only audit trail for this record
}

/// Tab 1 — free-form instruction note.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Zeroize, ZeroizeOnDrop)]
pub struct Instruction {
    pub id: String,
    pub title: String,
    pub description: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub history: Vec<Change>, // append-only audit trail for this record
}

/// Tab 2 — a trust/will document with a usage note and an attached file.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Zeroize, ZeroizeOnDrop)]
pub struct TrustWill {
    pub id: String,
    pub document: String,
    pub usage: String,
    /// Volume file id of the attached document, if any.
    pub file: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub history: Vec<Change>,
}

/// Tab 3 — an asset or liability.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Zeroize, ZeroizeOnDrop)]
pub struct AssetLiability {
    pub id: String,
    /// "Asset" or "Liability".
    pub kind: String,
    pub description: String,
    pub owner: String,
    /// Short title/name for the entry (shown under Owner in the editor and used as the
    /// list label when set). Added after `owner`; `#[serde(default)]` keeps older vaults
    /// (which lack it) loadable — the field defaults to "".
    #[serde(default)]
    pub title: String,
    pub approx_value: String,
    pub as_of_date: String,
    pub institution: String,
    /// Category taken from the external asset-types list.
    pub asset_type: String,
    // A vault saved before this field existed loads with the default, not an error.
    #[serde(default)]
    pub url: String,
    /// Beneficiary (chiefly for liabilities, but stored for any entry).
    #[serde(default)]
    pub beneficiary: String,
    /// Flagged for review.
    #[serde(default)]
    pub review: bool,
    /// Volume file id of the attached statement, if any.
    pub statement: Option<String>,
    /// Ids of the [`Account`] records this entry is linked to (e.g. the brokerage
    /// login plus the checking account that funds it). This is the vault's first
    /// record→record reference: account ids are stable for a record's whole life
    /// and the cross-vault merge copies records verbatim (id included), so a link
    /// survives save/reopen/merge. Deleting a linked account does NOT touch this
    /// list (additive/no-silent-loss policy) — the UIs warn at delete time and
    /// afterwards render the unresolvable id raw, like a missing `doc_path`.
    #[serde(default)]
    pub linked_accounts: Vec<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub history: Vec<Change>,
}

/// Tab 4 — a login/account (the original password-manager record).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Zeroize, ZeroizeOnDrop)]
pub struct Account {
    pub id: String,
    /// Short human title/name for this account entry. Shown in the list (when set)
    /// and filterable, like type/subtype/owner.
    #[serde(default)]
    pub title: String,
    /// Category taken from the external account-types list.
    pub account_type: String,
    /// Subtype connected to the account type (e.g. type "Financial" -> "IRA").
    #[serde(default)]
    pub account_subtype: String,
    pub owner: String,
    /// The latest username and password. Earlier ones, and the dates, are in `*_versions`.
    pub username: String,
    #[serde(default, skip_serializing_if = "Versions::is_empty")]
    pub username_versions: Versions,
    pub password: String,
    #[serde(default, skip_serializing_if = "Versions::is_empty")]
    pub password_versions: Versions,
    pub description: String,
    pub url: String,
    /// Date the account was closed, as `YYYY-MM-DD`. Blank while the account is
    /// open; the UIs hint the format but store it as free text (like the other
    /// date fields), so legacy/partial values are never rejected.
    #[serde(default)]
    pub closed_as_of: String,
    /// Flagged for review.
    #[serde(default)]
    pub review: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub history: Vec<Change>,
}

/// Tab 5 — a real-estate holding.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Zeroize, ZeroizeOnDrop)]
pub struct RealEstate {
    pub id: String,
    pub address: String,
    /// Who owns the property. Renamed from `ownership`; `#[serde(alias = "ownership")]`
    /// keeps older vaults (whose JSON key is `ownership`) loadable with their value
    /// intact — they re-save under `owner`. Also feeds the owner-first document folder.
    #[serde(alias = "ownership")]
    pub owner: String,
    pub taxes: String,
    pub hoa: String,
    pub income_account: String,
    pub financing_account: String,
    pub payment_account: String,
    /// Outstanding financing/mortgage balance (free text).
    #[serde(default)]
    pub financing_balance: String,
    /// Property-management portal login.
    #[serde(default)]
    pub property_mgmt_url: String,
    #[serde(default)]
    pub property_mgmt_username: String,
    #[serde(default, skip_serializing_if = "Versions::is_empty")]
    pub property_mgmt_username_versions: Versions,
    #[serde(default)]
    pub property_mgmt_password: String,
    #[serde(default, skip_serializing_if = "Versions::is_empty")]
    pub property_mgmt_password_versions: Versions,
    /// Free-form notes for the property-management portal.
    #[serde(default)]
    pub property_mgmt_comment: String,
    /// Insurance portal login.
    #[serde(default)]
    pub insurance_url: String,
    #[serde(default)]
    pub insurance_username: String,
    #[serde(default, skip_serializing_if = "Versions::is_empty")]
    pub insurance_username_versions: Versions,
    #[serde(default)]
    pub insurance_password: String,
    #[serde(default, skip_serializing_if = "Versions::is_empty")]
    pub insurance_password_versions: Versions,
    /// Free-form notes for the insurance portal.
    #[serde(default)]
    pub insurance_comment: String,
    /// HOA portal login.
    #[serde(default)]
    pub hoa_url: String,
    #[serde(default)]
    pub hoa_username: String,
    #[serde(default, skip_serializing_if = "Versions::is_empty")]
    pub hoa_username_versions: Versions,
    #[serde(default)]
    pub hoa_password: String,
    #[serde(default, skip_serializing_if = "Versions::is_empty")]
    pub hoa_password_versions: Versions,
    /// Free-form notes for the HOA portal.
    #[serde(default)]
    pub hoa_comment: String,
    /// Tax portal login (property-tax authority / payment site).
    #[serde(default)]
    pub tax_portal_url: String,
    #[serde(default)]
    pub tax_portal_username: String,
    #[serde(default, skip_serializing_if = "Versions::is_empty")]
    pub tax_portal_username_versions: Versions,
    #[serde(default)]
    pub tax_portal_password: String,
    #[serde(default, skip_serializing_if = "Versions::is_empty")]
    pub tax_portal_password_versions: Versions,
    /// Free-form notes for the tax portal.
    #[serde(default)]
    pub tax_portal_comment: String,
    /// Free-form comments.
    #[serde(default)]
    pub comments: String,
    /// Volume file ids of documents attached to this property (deed, policy,
    /// statements), all stored under `real-estate/<address>/`.
    #[serde(default)]
    pub documents: Vec<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub history: Vec<Change>,
}

/// Tab 6 — a tax filing for a given year, holding its uploaded documents.
/// Every document attached to a filing is stored together under the
/// `taxes/<year>/` virtual folder in the encrypted volume.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Zeroize, ZeroizeOnDrop)]
pub struct TaxFiling {
    pub id: String,
    /// Who the filing is for (e.g. "Jane", "Joint"). `#[serde(default)]` keeps
    /// older vaults (which predate this field) loadable — it defaults to "".
    /// Shown together with the year in the list label ("<owner> - <year>").
    #[serde(default)]
    pub owner: String,
    /// The filing/tax year, e.g. "2024". Also names the document folder.
    pub year: String,
    pub notes: String,
    /// Volume file ids of the documents attached to this filing year (all stored
    /// under `taxes/<year>/`). An entry can hold several documents.
    pub documents: Vec<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub history: Vec<Change>,
}

/// Tab 7 — a general document: a title, a free-form description, and a single
/// uploaded file. Its file is stored under `general-documents/<title>/<timestamp>/
/// [subfolder]/<filename>` in the encrypted volume.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Zeroize, ZeroizeOnDrop)]
pub struct GeneralDocument {
    pub id: String,
    pub title: String,
    pub description: String,
    /// Volume file id of the attached document, if any (single file per entry).
    pub file: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub history: Vec<Change>,
}

/// Tab 8 — one Ramadan year's zakat obligation: the year, what was due, and what has
/// been paid against it. The fourth column the UI shows, **Remaining, is never stored**:
/// it is recomputed from the other two by [`ZakatEntry::remaining`], so the vault cannot
/// hold a remainder that silently disagrees with the numbers it came from.
///
/// The two amounts are free text (not `f64`) for the same reason `AssetLiability::
/// approx_value` is: the user's own notation — "12,500", "$12,500", "12.5k" — is
/// preserved verbatim, and [`parse_approx_value`] does the lenient parse when a number
/// is actually needed.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Zeroize, ZeroizeOnDrop)]
pub struct ZakatEntry {
    pub id: String,
    /// The Ramadan (Hijri) year the obligation belongs to, e.g. "1446". Free text, so a
    /// user who tracks it as "1446 / 2025" can write exactly that.
    pub ramadan_year: String,
    /// Amount due for that year, as typed.
    pub amount_due: String,
    /// Amount paid so far against that year, as typed.
    pub amount_paid: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub history: Vec<Change>,
}

impl ZakatEntry {
    /// Remaining = due − paid.
    ///
    /// A **blank** amount counts as zero (a year with a due amount and nothing paid yet
    /// still has a meaningful remainder). A **non-blank but unparseable** amount yields
    /// `None` — the UI renders that as "—" rather than inventing a number, because
    /// quietly treating "ask Dad" as 0 would understate what is still owed.
    pub fn remaining(&self) -> Option<f64> {
        // `?` on each side propagates the `None` from an unparseable (non-blank) field.
        let v = zakat_amount(&self.amount_due)? - zakat_amount(&self.amount_paid)?;
        // ...but two individually-FINITE amounts can still overflow on subtraction:
        // `1.7e308 - -1.7e308` is +inf, and `parse_approx_value` accepts both sides. The
        // GUI happens to survive that because `fmt_money` guards non-finite values, but
        // the CSV export and the FFI format this number raw and so emitted the literal
        // text "inf" — a value the FFI's own DTO contract says is impossible (audit
        // 2026-09-16 F-3). Guarding HERE rather than at each boundary is what keeps the
        // table, the totals, the CSV and the phone from disagreeing: a remainder that is
        // not a real number is reported as "cannot be worked out", exactly like an
        // unreadable amount.
        v.is_finite().then_some(v)
    }
}

/// Stamp a freshly-built record with an id and creation/update timestamps.
macro_rules! new_record {
    ($ty:ident) => {{
        let now = unix_now();
        let mut r = $ty::default();
        r.id = random_id()?;
        r.created_at = now;
        r.updated_at = now;
        r
    }};
}

impl Urgent {
    pub fn new() -> Result<Self, CryptoError> {
        Ok(new_record!(Urgent))
    }
}
impl Instruction {
    pub fn new() -> Result<Self, CryptoError> {
        Ok(new_record!(Instruction))
    }
}
impl TrustWill {
    pub fn new() -> Result<Self, CryptoError> {
        Ok(new_record!(TrustWill))
    }
}
impl AssetLiability {
    pub fn new() -> Result<Self, CryptoError> {
        // This type defaults to an "Asset" (vs "Liability"), so it overrides the
        // field after the macro builds the base record.
        let mut r = new_record!(AssetLiability);
        r.kind = "Asset".to_string();
        Ok(r)
    }
}
impl Account {
    pub fn new() -> Result<Self, CryptoError> {
        Ok(new_record!(Account))
    }
}

/// One-off bulk maintenance: left/right-trim every field on every record in `list`,
/// routing each changed record through [`upsert`] so the trim is recorded in that
/// record's history (old -> new) and bumps `updated_at`. Returns how many changed.
/// Generic over any [`Record`] type via its [`Record::trim_fields`].
pub fn trim_all<R: Record>(list: &mut Vec<R>) -> usize {
    // Trim clones first (so we don't mutate while iterating), collect the ones that
    // actually changed, then upsert them back by id.
    let mut changed: Vec<R> = Vec::new();
    for r in list.iter() {
        let mut t = r.clone();
        if t.trim_fields() {
            changed.push(t);
        }
    }
    let n = changed.len();
    for t in changed {
        upsert(list, t);
    }
    n
}

/// Trim EVERY field on EVERY record across ALL tabs of the vault. Returns the total
/// number of records changed. Backs the "Trim all fields" maintenance action so the
/// whole vault — not just accounts — has its leading/trailing whitespace removed.
pub fn trim_all_records(vault: &mut Vault) -> usize {
    trim_all(&mut vault.urgent)
        + trim_all(&mut vault.instructions)
        + trim_all(&mut vault.trust_wills)
        + trim_all(&mut vault.assets)
        + trim_all(&mut vault.accounts)
        + trim_all(&mut vault.real_estate)
        + trim_all(&mut vault.tax_filings)
        + trim_all(&mut vault.general_documents)
        + trim_all(&mut vault.zakat)
}
impl RealEstate {
    pub fn new() -> Result<Self, CryptoError> {
        Ok(new_record!(RealEstate))
    }
}
impl TaxFiling {
    pub fn new() -> Result<Self, CryptoError> {
        Ok(new_record!(TaxFiling))
    }
}
impl GeneralDocument {
    pub fn new() -> Result<Self, CryptoError> {
        Ok(new_record!(GeneralDocument))
    }
}
impl ZakatEntry {
    pub fn new() -> Result<Self, CryptoError> {
        Ok(new_record!(ZakatEntry))
    }
}

// --- Record trait impls (per-type fields + diff) -----------------------------

/// Generate the boilerplate `Record` impl. The id/timestamp/history accessors
/// are identical across types; the per-type `diff` and `label` are passed as
/// non-capturing closures (which coerce to `fn` pointers).
macro_rules! impl_record {
    ($ty:ty, $diff:expr, $label:expr, $trim:expr $(, $slots:expr)?) => {
        impl Record for $ty {
            fn id(&self) -> &str {
                &self.id
            }
            fn created_at(&self) -> i64 {
                self.created_at
            }
            fn updated_at(&self) -> i64 {
                self.updated_at
            }
            fn set_created_at(&mut self, at: i64) {
                self.created_at = at;
            }
            fn set_updated_at(&mut self, at: i64) {
                self.updated_at = at;
            }
            fn history_mut(&mut self) -> &mut Vec<Change> {
                &mut self.history
            }
            fn diff(&self, new: &Self, at: i64) -> Vec<Change> {
                let mut out = Vec::new();
                let f: fn(&$ty, &$ty, i64, &mut Vec<Change>) = $diff;
                f(self, new, at, &mut out);
                out
            }
            fn label(&self) -> String {
                let f: fn(&$ty) -> String = $label;
                f(self)
            }
            fn trim_fields(&mut self) -> bool {
                let f: fn(&mut $ty) -> bool = $trim;
                f(self)
            }
            $(fn slots(&mut self) -> Vec<Slot<'_>> {
                let f: fn(&mut $ty) -> Vec<Slot<'_>> = $slots;
                f(self)
            })?
        }
    };
}

// Each call passes the type, a diff closure and a label closure. Diff closure arguments:
// `s` = old record, `n` = new record, `at` = timestamp, `out` = changes to append to.
impl_record!(
    Urgent,
    |s: &Urgent, n: &Urgent, at: i64, out: &mut Vec<Change>| {
        track(out, at, "title", &s.title, &n.title);
        track(out, at, "description", &s.description, &n.description);
    },
    |l: &Urgent| if l.title.is_empty() { "(urgent note)".to_string() } else { l.title.clone() },
    |r: &mut Urgent| trim_strings_in_place(&mut [&mut r.title, &mut r.description])
);

impl_record!(
    Instruction,
    |s: &Instruction, n: &Instruction, at: i64, out: &mut Vec<Change>| {
        track(out, at, "title", &s.title, &n.title);
        track(out, at, "description", &s.description, &n.description);
    },
    |l: &Instruction| if l.title.is_empty() { "(untitled)".to_string() } else { l.title.clone() },
    |r: &mut Instruction| trim_strings_in_place(&mut [&mut r.title, &mut r.description])
);

impl_record!(
    TrustWill,
    |s: &TrustWill, n: &TrustWill, at: i64, out: &mut Vec<Change>| {
        track(out, at, "document", &s.document, &n.document);
        track(out, at, "usage", &s.usage, &n.usage);
        // `file` is an `Option`, not a string, so it's compared directly (rather
        // than via `track`) and logged without exposing the file id.
        if s.file != n.file {
            out.push(Change { at, action: "updated".into(), detail: "attached file changed".into() });
        }
    },
    |l: &TrustWill| if l.document.is_empty() { "(untitled)".to_string() } else { l.document.clone() },
    |r: &mut TrustWill| trim_strings_in_place(&mut [&mut r.document, &mut r.usage])
);

impl_record!(
    AssetLiability,
    |s: &AssetLiability, n: &AssetLiability, at: i64, out: &mut Vec<Change>| {
        track(out, at, "kind", &s.kind, &n.kind);
        track(out, at, "description", &s.description, &n.description);
        track(out, at, "owner", &s.owner, &n.owner);
        track(out, at, "title", &s.title, &n.title);
        track(out, at, "approx_value", &s.approx_value, &n.approx_value);
        track(out, at, "as_of_date", &s.as_of_date, &n.as_of_date);
        track(out, at, "institution", &s.institution, &n.institution);
        track(out, at, "type", &s.asset_type, &n.asset_type);
        track(out, at, "url", &s.url, &n.url);
        track(out, at, "beneficiary", &s.beneficiary, &n.beneficiary);
        track_bool(out, at, "review", s.review, n.review);
        if s.statement != n.statement {
            out.push(Change { at, action: "updated".into(), detail: "statement document changed".into() });
        }
        // Like `statement`, the link list is compared directly and logged without
        // exposing the raw account ids (they are meaningless in a history line).
        if s.linked_accounts != n.linked_accounts {
            out.push(Change { at, action: "updated".into(), detail: "linked accounts changed".into() });
        }
    },
    |l: &AssetLiability| {
        // Prefer the (new) title for the list label; fall back to the description, then a
        // placeholder. Gate on the TRIMMED value (matching `asset_tree`'s leaf label), so a
        // whitespace-only title doesn't show as a blank label in the flat list while the
        // grouped tree falls back to the description.
        let d = if !l.title.trim().is_empty() {
            l.title.as_str()
        } else if !l.description.trim().is_empty() {
            l.description.as_str()
        } else {
            "(no description)"
        };
        format!("[{}] {d}", l.kind)
    },
    |r: &mut AssetLiability| {
        trim_strings_in_place(&mut [
            &mut r.kind,
            &mut r.description,
            &mut r.owner,
            &mut r.title,
            &mut r.approx_value,
            &mut r.as_of_date,
            &mut r.institution,
            &mut r.asset_type,
            &mut r.url,
            &mut r.beneficiary,
        ])
    }
);

impl_record!(
    Account,
    |s: &Account, n: &Account, at: i64, out: &mut Vec<Change>| {
        track(out, at, "title", &s.title, &n.title);
        track(out, at, "type", &s.account_type, &n.account_type);
        track(out, at, "subtype", &s.account_subtype, &n.account_subtype);
        track(out, at, "owner", &s.owner, &n.owner);
        track(out, at, "username", &s.username, &n.username);
        // Full before/after of the password is recorded (accepted decision).
        track(out, at, "password", &s.password, &n.password);
        track(out, at, "description", &s.description, &n.description);
        track(out, at, "url", &s.url, &n.url);
        track(out, at, "closed_as_of", &s.closed_as_of, &n.closed_as_of);
        track_bool(out, at, "review", s.review, n.review);
    },
    |l: &Account| {
        // List display: "Title - Account Type - Username", joined by " - ", with the
        // title omitted when blank. The third part is the username, falling back to
        // the owner when there is no username. Empty parts are dropped (no dangling
        // separators); a wholly-empty record shows "(account)".
        let who = if l.username.trim().is_empty() { l.owner.trim() } else { l.username.trim() };
        let mut parts: Vec<&str> = Vec::new();
        if !l.title.trim().is_empty() {
            parts.push(l.title.trim());
        }
        if !l.account_type.trim().is_empty() {
            parts.push(l.account_type.trim());
        }
        if !who.is_empty() {
            parts.push(who);
        }
        if parts.is_empty() { "(account)".to_string() } else { parts.join(" - ") }
    },
    |r: &mut Account| {
        // Every text field, including the password (accepted policy). `review`,
        // id, timestamps, and history are deliberately excluded.
        trim_strings_in_place(&mut [
            &mut r.title,
            &mut r.account_type,
            &mut r.account_subtype,
            &mut r.owner,
            &mut r.username,
            &mut r.password,
            &mut r.url,
            &mut r.closed_as_of,
            &mut r.description,
        ]) | trim_older(r.slots())
    },
    |r: &mut Account| {
        vec![
            Slot::new("username", &mut r.username, &mut r.username_versions),
            Slot::new("password", &mut r.password, &mut r.password_versions),
        ]
    }
);

impl_record!(
    RealEstate,
    |s: &RealEstate, n: &RealEstate, at: i64, out: &mut Vec<Change>| {
        track(out, at, "address", &s.address, &n.address);
        track(out, at, "owner", &s.owner, &n.owner);
        track(out, at, "taxes", &s.taxes, &n.taxes);
        track(out, at, "hoa", &s.hoa, &n.hoa);
        track(out, at, "income_account", &s.income_account, &n.income_account);
        track(out, at, "financing_account", &s.financing_account, &n.financing_account);
        track(out, at, "financing_balance", &s.financing_balance, &n.financing_balance);
        track(out, at, "payment_account", &s.payment_account, &n.payment_account);
        track(out, at, "property_mgmt_url", &s.property_mgmt_url, &n.property_mgmt_url);
        track(out, at, "property_mgmt_username", &s.property_mgmt_username, &n.property_mgmt_username);
        track(out, at, "property_mgmt_password", &s.property_mgmt_password, &n.property_mgmt_password);
        track(out, at, "property_mgmt_comment", &s.property_mgmt_comment, &n.property_mgmt_comment);
        track(out, at, "insurance_url", &s.insurance_url, &n.insurance_url);
        track(out, at, "insurance_username", &s.insurance_username, &n.insurance_username);
        track(out, at, "insurance_password", &s.insurance_password, &n.insurance_password);
        track(out, at, "insurance_comment", &s.insurance_comment, &n.insurance_comment);
        track(out, at, "hoa_url", &s.hoa_url, &n.hoa_url);
        track(out, at, "hoa_username", &s.hoa_username, &n.hoa_username);
        track(out, at, "hoa_password", &s.hoa_password, &n.hoa_password);
        track(out, at, "hoa_comment", &s.hoa_comment, &n.hoa_comment);
        track(out, at, "tax_portal_url", &s.tax_portal_url, &n.tax_portal_url);
        track(out, at, "tax_portal_username", &s.tax_portal_username, &n.tax_portal_username);
        track(out, at, "tax_portal_password", &s.tax_portal_password, &n.tax_portal_password);
        track(out, at, "tax_portal_comment", &s.tax_portal_comment, &n.tax_portal_comment);
        track(out, at, "comments", &s.comments, &n.comments);
        if s.documents != n.documents {
            out.push(Change {
                at,
                action: "updated".into(),
                detail: format!("documents: {} -> {}", s.documents.len(), n.documents.len()),
            });
        }
    },
    |l: &RealEstate| if l.address.is_empty() { "(no address)".to_string() } else { l.address.clone() },
    |r: &mut RealEstate| {
        // Every text field, including the four portal passwords. `documents` (volume
        // ids), id, timestamps, and history are excluded.
        trim_strings_in_place(&mut [
            &mut r.address,
            &mut r.owner,
            &mut r.taxes,
            &mut r.hoa,
            &mut r.income_account,
            &mut r.financing_account,
            &mut r.payment_account,
            &mut r.financing_balance,
            &mut r.property_mgmt_url,
            &mut r.property_mgmt_username,
            &mut r.property_mgmt_password,
            &mut r.property_mgmt_comment,
            &mut r.insurance_url,
            &mut r.insurance_username,
            &mut r.insurance_password,
            &mut r.insurance_comment,
            &mut r.hoa_url,
            &mut r.hoa_username,
            &mut r.hoa_password,
            &mut r.hoa_comment,
            &mut r.tax_portal_url,
            &mut r.tax_portal_username,
            &mut r.tax_portal_password,
            &mut r.tax_portal_comment,
            &mut r.comments,
        ]) | trim_older(r.slots())
    },
    |r: &mut RealEstate| {
        vec![
            Slot::new("property_mgmt_username", &mut r.property_mgmt_username, &mut r.property_mgmt_username_versions),
            Slot::new("property_mgmt_password", &mut r.property_mgmt_password, &mut r.property_mgmt_password_versions),
            Slot::new("insurance_username", &mut r.insurance_username, &mut r.insurance_username_versions),
            Slot::new("insurance_password", &mut r.insurance_password, &mut r.insurance_password_versions),
            Slot::new("hoa_username", &mut r.hoa_username, &mut r.hoa_username_versions),
            Slot::new("hoa_password", &mut r.hoa_password, &mut r.hoa_password_versions),
            Slot::new("tax_portal_username", &mut r.tax_portal_username, &mut r.tax_portal_username_versions),
            Slot::new("tax_portal_password", &mut r.tax_portal_password, &mut r.tax_portal_password_versions),
        ]
    }
);

impl_record!(
    TaxFiling,
    |s: &TaxFiling, n: &TaxFiling, at: i64, out: &mut Vec<Change>| {
        track(out, at, "owner", &s.owner, &n.owner);
        track(out, at, "year", &s.year, &n.year);
        track(out, at, "notes", &s.notes, &n.notes);
        // Log document-count changes without exposing the volume file ids.
        if s.documents != n.documents {
            out.push(Change {
                at,
                action: "updated".into(),
                detail: format!("documents: {} -> {}", s.documents.len(), n.documents.len()),
            });
        }
    },
    // List label: "<owner> - <year>" when both are set. Falls back to just the
    // owner, the legacy "Taxes <year>" (owner-less vaults), or "(no year)".
    |l: &TaxFiling| {
        let owner = l.owner.trim();
        let year = l.year.trim();
        match (owner.is_empty(), year.is_empty()) {
            (false, false) => format!("{owner} - {year}"),
            (false, true) => owner.to_string(),
            (true, false) => format!("Taxes {year}"),
            (true, true) => "(no year)".to_string(),
        }
    },
    |r: &mut TaxFiling| trim_strings_in_place(&mut [&mut r.owner, &mut r.year, &mut r.notes])
);

impl_record!(
    GeneralDocument,
    |s: &GeneralDocument, n: &GeneralDocument, at: i64, out: &mut Vec<Change>| {
        track(out, at, "title", &s.title, &n.title);
        track(out, at, "description", &s.description, &n.description);
        // `file` is an Option holding a volume id; log changes without exposing it.
        if s.file != n.file {
            out.push(Change { at, action: "updated".into(), detail: "attached file changed".into() });
        }
    },
    |l: &GeneralDocument| if l.title.is_empty() { "(untitled)".to_string() } else { l.title.clone() },
    |r: &mut GeneralDocument| trim_strings_in_place(&mut [&mut r.title, &mut r.description])
);

impl_record!(
    ZakatEntry,
    |s: &ZakatEntry, n: &ZakatEntry, at: i64, out: &mut Vec<Change>| {
        track(out, at, "ramadan_year", &s.ramadan_year, &n.ramadan_year);
        track(out, at, "amount_due", &s.amount_due, &n.amount_due);
        track(out, at, "amount_paid", &s.amount_paid, &n.amount_paid);
        // `remaining` is derived, not stored, so there is nothing of its own to track —
        // any change to it is already implied by the two amounts logged above.
    },
    |l: &ZakatEntry| {
        let year = l.ramadan_year.trim();
        if year.is_empty() { "(no year)".to_string() } else { format!("Ramadan {year}") }
    },
    |r: &mut ZakatEntry| {
        trim_strings_in_place(&mut [&mut r.ramadan_year, &mut r.amount_due, &mut r.amount_paid])
    }
);

// --- Vault settings ----------------------------------------------------------

/// User-configurable vault settings, stored (encrypted) inside the vault.
// Note: no `Default` in the derive list — a custom one is written by hand below
// because the default cap isn't the numeric zero.
#[derive(Serialize, Deserialize, Clone, Debug, Zeroize, ZeroizeOnDrop)]
pub struct VaultSettings {
    /// Per-partition document-volume size cap (bytes). A new document that would
    /// push the active partition past this rolls into a fresh partition.
    pub volume_max_size: u64,
    /// Opt-in in-place redundancy for `vault.pmv` (see `docs/DESIGN.md` §12.8).
    /// `0` (the default) = off: just the single `vault.pmv`. `N >= 1` = also write a
    /// same-generation mirror (`vault.pmv.mirror`) AND retain the last `N` prior
    /// generations (`vault.pmv.bak1`..`bakN`), so a bit-rotted vault file can be
    /// recovered in place. This is a complement to off-device backups, NOT a
    /// replacement, and it leaves more encrypted copies of old secrets on disk.
    /// `#[serde(default)]` keeps vaults written before this field existed loadable
    /// (they decode as `0`).
    #[serde(default)]
    pub redundancy: u32,
}

impl Default for VaultSettings {
    fn default() -> Self {
        VaultSettings { volume_max_size: crate::storage::DEFAULT_VOLUME_MAX_SIZE, redundancy: 0 }
    }
}

/// The decrypted contents of a vault: all six record collections plus the
/// volume manifest, access time, and vault-level audit log. Wipes on drop.
// The top-level in-memory object. `ZeroizeOnDrop` erases the whole vault, every record
// included, when it leaves scope; `#[serde(default)]` on each field keeps older vaults
// loadable when fields are added.
#[derive(Serialize, Deserialize, Clone, Debug, Default, Zeroize, ZeroizeOnDrop)]
pub struct Vault {
    #[serde(default)]
    pub version: u8,
    /// The vaultis release that last WROTE this vault, e.g. `"0.5.1"` — set on every
    /// writable open, so it names the code that produced the bytes on disk. `None` for a
    /// vault last written before the field existed (0.5.0 and earlier). It decides what a
    /// writable open does first: a vault last written by an OLDER release is copied to
    /// `vaultis-backups/` before this release writes anything, and one written by a NEWER
    /// release is refused for writing (see `vault/upgrade.rs`). Inside the encrypted body,
    /// not beside it, so it cannot be edited to switch the safety copy off.
    /// `#[serde(default)]` keeps older vaults loadable; older releases ignore the field.
    #[serde(default)]
    pub written_by: Option<String>,
    /// Monotonically increasing write counter, bumped on every successful save.
    /// Surfaced on unlock so a user can notice a whole-file rollback to an older
    /// snapshot (see `docs/DESIGN.md` §9.12).
    #[serde(default)]
    pub generation: u64,
    #[serde(default)]
    pub last_opened_at: i64,
    /// When a change to this vault was last committed: every `save()` and every staged
    /// rewrite (password change, compaction) sets it; the open-time refresh of
    /// `last_opened_at` does not, so merely opening a vault never moves it. Shown on the
    /// Config screen. Inside the encrypted body, so it is authenticated — unlike the
    /// plaintext `last_update_<UTC>` marker and `vault.pmv`'s mtime, which anyone with
    /// write access to the folder can set. `0` = last written before this field existed
    /// (`#[serde(default)]`); older releases ignore the field.
    #[serde(default)]
    pub last_updated_at: i64,
    /// URGENT notes (Tab 0). `#[serde(default)]` keeps vaults written before this tab
    /// existed loadable — a missing key decodes to an empty list.
    #[serde(default)]
    pub urgent: Vec<Urgent>,
    #[serde(default)]
    pub instructions: Vec<Instruction>,
    #[serde(default)]
    pub trust_wills: Vec<TrustWill>,
    #[serde(default)]
    pub assets: Vec<AssetLiability>,
    #[serde(default)]
    pub accounts: Vec<Account>,
    #[serde(default)]
    pub real_estate: Vec<RealEstate>,
    /// Tax filings (the Taxes tab); each year's documents live under `taxes/<year>/`.
    #[serde(default)]
    pub tax_filings: Vec<TaxFiling>,
    /// General documents (the General Documents tab); each entry's single file lives
    /// under `general-documents/<title>/<timestamp>/[subfolder]/`.
    #[serde(default)]
    pub general_documents: Vec<GeneralDocument>,
    /// Zakat obligations by Ramadan year (the Zakat tab). No documents — the tab is a
    /// four-column ledger. `#[serde(default)]` keeps vaults written before this tab
    /// existed loadable: a missing key decodes to an empty list.
    #[serde(default)]
    pub zakat: Vec<ZakatEntry>,
    /// Stable random id binding the document volumes/manifests to this vault (so a
    /// foreign or swapped volume/manifest fails authentication). Set on create.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub settings: VaultSettings,
    #[serde(default)]
    pub audit: Vec<Change>,
    /// Tombstones: blob ids explicitly removed via `remove_document`. A lazy delete
    /// only drops the manifest entry, leaving the encrypted frame as garbage until the
    /// next volume rewrite — so a manifest-loss rebuild (which re-scans the volume)
    /// would otherwise RESURRECT a deleted document, and a later compact would bake it
    /// in permanently (audit R-2). Recording the id here (authenticated inside
    /// vault.pmv) lets the doc readers suppress a resurrected frame and lets a volume
    /// rewrite drop it for good. Cleared by `staged_rewrite` once the volume has been
    /// fully re-encrypted (the tombstoned frames then no longer exist on disk). These
    /// are non-secret random hex ids.
    #[serde(default)]
    pub deleted_docs: Vec<String>,
    /// The editable category lists for the dropdowns, stored in the vault itself
    /// (not in external files). A vault that predates this field falls back to
    /// the built-in defaults. Category names are not secrets, so they are skipped
    /// by the zeroize-on-drop wipe.
    // A vault without this field gets the built-in category lists, not empty ones.
    #[serde(default = "crate::types::TypeLists::with_defaults")]
    // Not wiped on drop: category names aren't secret, and `TypeLists` isn't `Zeroize`.
    #[zeroize(skip)]
    pub categories: crate::types::TypeLists,
}

#[cfg(test)]
#[path = "records_tests.rs"]
mod tests;

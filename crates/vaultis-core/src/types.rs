//! Editable category lists used by the UI dropdowns. Asset/Liability types are a
//! flat list; Account types are **hierarchical** — each type has a set of
//! connected subtypes (e.g. "Financial" -> ["Bank", "IRA"]).
//!
//! These lists are stored **inside the encrypted vault** (see [`crate::records::Vault`]),
//! not in external files: a newly created vault is seeded with the built-in
//! defaults below, and the Config screen adds new types/subtypes by mutating the
//! vault and saving it. So there is nothing on disk to read at startup and no
//! unencrypted category file to leak.

use serde::{Deserialize, Serialize};

// The seed Asset/Liability type names.
const ASSET_DEFAULTS: &[&str] = &[
    "Cash", "Checking", "Savings", "Brokerage", "Retirement", "Real Estate",
    "Vehicle", "Business", "Insurance", "Loan", "Mortgage", "Credit Card", "Other",
];

/// An account type and its connected subtypes.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountType {
    pub name: String,
    // Older vault JSON without this field loads with an empty list.
    #[serde(default)]
    pub subtypes: Vec<String>,
}

fn account_defaults() -> Vec<AccountType> {
    let mk = |name: &str, subs: &[&str]| AccountType {
        name: name.to_string(),
        subtypes: subs.iter().map(|s| s.to_string()).collect(),
    };
    vec![
        mk("Financial", &["Bank", "Brokerage", "IRA", "401k", "Credit Card"]),
        mk("Utilities", &["Electric", "Gas", "Water", "Internet", "Phone"]),
        mk("Travel", &["Airline", "Hotel", "Car Rental"]),
        mk("Email", &[]),
        mk("Subscription", &[]),
        mk("Other", &[]),
    ]
}

/// The category lists, embedded in the vault. The mutators here only update the
/// in-memory lists and report whether anything changed; **persistence happens
/// when the owning [`crate::vault::OpenVault`] is saved**, so the lists live and
/// die with the encrypted vault.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct TypeLists {
    // Tolerate older vault JSON that lacks these fields.
    #[serde(default)]
    pub asset: Vec<String>,
    #[serde(default)]
    pub account: Vec<AccountType>,
}

impl TypeLists {
    /// The built-in defaults, seeded into a newly created vault (and used as the
    /// serde fallback for a vault that predates this field).
    pub fn with_defaults() -> Self {
        TypeLists {
            asset: ASSET_DEFAULTS.iter().map(|s| s.to_string()).collect(),
            account: account_defaults(),
        }
    }

    // --- Account (hierarchical) ---------------------------------------------

    /// The account type names, for the type dropdown/filter.
    // Returns a fresh Vec, so the caller can't mutate the internal lists.
    pub fn account_type_names(&self) -> Vec<String> {
        self.account.iter().map(|t| t.name.clone()).collect()
    }

    /// The subtypes connected to `type_name` (empty if unknown). Case-insensitive.
    pub fn subtypes_for(&self, type_name: &str) -> Vec<String> {
        self.account
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(type_name))
            .map(|t| t.subtypes.clone())
            .unwrap_or_default()
    }

    // --- Mutators (in-memory only; the vault save persists them) -------------

    /// Add a new Asset/Liability type (trimmed, case-insensitive dedup). Returns
    /// whether it was newly added.
    pub fn add_asset_type(&mut self, name: &str) -> bool {
        add_sorted(&mut self.asset, name)
    }

    /// Add a new account type (no subtypes). Returns whether it was newly added.
    pub fn add_account_type(&mut self, name: &str) -> bool {
        let name = name.trim();
        // Reject blank or duplicate (case-insensitive).
        if name.is_empty() || self.account.iter().any(|t| t.name.eq_ignore_ascii_case(name)) {
            return false;
        }
        self.account.push(AccountType { name: name.to_string(), subtypes: Vec::new() });
        self.account.sort_by(|a, b| a.name.cmp(&b.name));
        true
    }

    /// Add a subtype under an existing account type. Returns whether it was added
    /// (false if the type is unknown or the subtype already exists/is blank).
    pub fn add_account_subtype(&mut self, type_name: &str, subtype: &str) -> bool {
        let subtype = subtype.trim();
        if subtype.is_empty() {
            return false;
        }
        let Some(t) = self.account.iter_mut().find(|t| t.name.eq_ignore_ascii_case(type_name))
        else {
            return false;
        };
        // Reject if this subtype already exists (case-insensitive).
        if t.subtypes.iter().any(|s| s.eq_ignore_ascii_case(subtype)) {
            return false;
        }
        t.subtypes.push(subtype.to_string());
        t.subtypes.sort();
        true
    }

    // --- Learning the types records use (sync at open, merge) -----------------
    // A record's type can be UNTRUSTED (it arrived by merge or import-tree), so it passes
    // through `display_safe` BEFORE it enters a list: a bidi/zero-width-spoofed type is
    // never stored raw. Idempotent, and a no-op for normal names.

    /// Add the type an asset record uses, if missing. Returns how many entries were
    /// added (0 or 1).
    pub(crate) fn learn_asset_type(&mut self, asset_type: &str) -> usize {
        let t = crate::records::display_safe(asset_type.trim());
        usize::from(!t.is_empty() && self.add_asset_type(&t))
    }

    /// Add the type and subtype an account record uses, if missing; a subtype is only
    /// learned under a non-empty type. Returns how many entries were added (0 to 2).
    pub(crate) fn learn_account_type(&mut self, account_type: &str, account_subtype: &str) -> usize {
        let t = crate::records::display_safe(account_type.trim());
        if t.is_empty() {
            return 0;
        }
        let mut added = usize::from(self.add_account_type(&t));
        let st = crate::records::display_safe(account_subtype.trim());
        if !st.is_empty() && self.add_account_subtype(&t, &st) {
            added += 1;
        }
        added
    }

    // --- Removers (in-memory only; the vault save persists them) -------------
    // NOTE: these only edit the lists. The "is this type still used by a record?"
    // and "block deleting a type that still has subtypes" policy lives in
    // `OpenVault::remove_*` (it needs the records, which TypeLists cannot see).

    /// Remove an Asset/Liability type (case-insensitive). Returns whether removed.
    pub fn remove_asset_type(&mut self, name: &str) -> bool {
        let before = self.asset.len();
        // Drop every case-insensitive match; the length change tells us if anything went.
        self.asset.retain(|t| !t.eq_ignore_ascii_case(name));
        self.asset.len() != before
    }

    /// Remove an account type **and its subtype list** (case-insensitive). Returns
    /// whether removed. Callers gate this on "no subtypes / not in use" themselves.
    pub fn remove_account_type(&mut self, name: &str) -> bool {
        let before = self.account.len();
        self.account.retain(|t| !t.name.eq_ignore_ascii_case(name));
        self.account.len() != before
    }

    /// Remove a subtype from an account type (case-insensitive). Returns whether
    /// removed (false if the type is unknown or the subtype was absent).
    pub fn remove_account_subtype(&mut self, type_name: &str, subtype: &str) -> bool {
        let Some(t) = self.account.iter_mut().find(|t| t.name.eq_ignore_ascii_case(type_name)) else {
            return false;
        };
        let before = t.subtypes.len();
        t.subtypes.retain(|s| !s.eq_ignore_ascii_case(subtype));
        t.subtypes.len() != before
    }
}

/// Insert `name` (trimmed) into `list` if not already present (case-insensitive),
/// keeping it sorted. Returns true if it was added.
fn add_sorted(list: &mut Vec<String>, name: &str) -> bool {
    let name = name.trim();
    if name.is_empty() || list.iter().any(|t| t.eq_ignore_ascii_case(name)) {
        return false;
    }
    list.push(name.to_string());
    list.sort();
    true
}

#[cfg(test)]
#[path = "types_tests.rs"]
mod tests;

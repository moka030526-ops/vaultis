//! The earlier values of a login's username or password, each with the date it was created.
//!
//! The record's own `username` / `password` field always holds the LATEST value, so search,
//! merge and the phone app need to know nothing about versions. The [`Versions`] beside it
//! holds the latest value's date and the earlier values.
//!
//! Dates are unix seconds, with two special values: `0` is a value entered in the edit
//! under way, dated when the record is saved, and [`NOT_RECORDED`] is a value whose date
//! cannot be known any more.

use super::*;

/// The date of a value that was saved before values had dates ([`date_values`]), in a
/// record whose history has since been trimmed.
pub const NOT_RECORDED: i64 = -1;

/// One earlier value and the time it was created.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Zeroize, ZeroizeOnDrop)]
pub struct DatedValue {
    pub at: i64,
    pub value: String,
}

/// The dates and earlier values of one username or password field.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Zeroize, ZeroizeOnDrop)]
pub struct Versions {
    /// When the latest value was created.
    #[serde(default)]
    pub at: i64,
    /// The earlier values, newest first.
    #[serde(default)]
    pub older: Vec<DatedValue>,
    /// Set while the latest value is a new one not saved yet ([`Slot::create`]): how many
    /// earlier values the saved record has. Never stored.
    #[serde(skip)]
    pub unsaved: Option<usize>,
}

impl Versions {
    /// Nothing to store: keeps the key out of the vault for a login that has no value.
    pub fn is_empty(&self) -> bool {
        self.at == 0 && self.older.is_empty()
    }
}

/// One username or password of a record: its history name, its latest value, its versions.
pub struct Slot<'a> {
    pub field: &'static str,
    pub value: &'a mut String,
    pub versions: &'a mut Versions,
}

impl<'a> Slot<'a> {
    pub fn new(field: &'static str, value: &'a mut String, versions: &'a mut Versions) -> Self {
        Slot { field, value, versions }
    }

    /// Make `new` the latest value and keep the present one as an earlier value. Until the
    /// record is saved, doing it again replaces the new value instead of keeping that too.
    pub fn create(&mut self, new: String) {
        if self.versions.unsaved.is_none() {
            self.versions.unsaved = Some(self.versions.older.len());
            if !self.value.trim().is_empty() {
                // MOVED, not copied, so no second copy of a password is left behind.
                let kept = DatedValue { at: self.versions.at, value: std::mem::take(self.value) };
                self.versions.older.insert(0, kept);
            }
        }
        self.value.zeroize();
        *self.value = new;
        self.versions.at = 0;
    }

    /// Finish the slot for saving: undo a new value left blank, and date what was entered
    /// in this edit. [`upsert`] does this to every slot of the record.
    pub(super) fn settle(&mut self, now: i64) {
        if let Some(saved) = self.versions.unsaved.take()
            && self.value.trim().is_empty()
            && self.versions.older.len() > saved
        {
            let mut last = self.versions.older.remove(0);
            *self.value = std::mem::take(&mut last.value);
            self.versions.at = last.at;
        }
        if self.value.trim().is_empty() {
            self.versions.at = 0;
        } else if self.versions.at == 0 {
            self.versions.at = now;
        }
        for earlier in self.versions.older.iter_mut().filter(|d| d.at == 0) {
            earlier.at = now;
        }
    }
}

/// [`Record::trim_fields`] for the earlier values. Returns whether anything changed.
pub(super) fn trim_older(slots: Vec<Slot<'_>>) -> bool {
    let mut older: Vec<&mut String> =
        slots.into_iter().flat_map(|s| &mut s.versions.older).map(|d| &mut d.value).collect();
    trim_strings_in_place(&mut older)
}

/// Date the values a release without dates saved, from their record's history: the last
/// change of that field, else the record's creation. Done in memory at every open, so that
/// trimming the history afterwards no longer loses the dates.
pub(crate) fn date_values(vault: &mut Vault) {
    fn date_all<R: Record>(list: &mut [R]) {
        for rec in list {
            let history = std::mem::take(rec.history_mut());
            for slot in rec.slots().into_iter().filter(|s| s.versions.at == 0 && !s.value.trim().is_empty()) {
                let set_it = |c: &&Change| {
                    c.action == "created" || c.detail.strip_prefix(slot.field).is_some_and(|d| d.starts_with(": "))
                };
                let at = history.iter().rev().find(set_it).map(|c| c.at);
                slot.versions.at = at.filter(|at| *at > 0).unwrap_or(NOT_RECORDED);
            }
            *rec.history_mut() = history;
        }
    }
    date_all(&mut vault.accounts);
    date_all(&mut vault.real_estate);
}

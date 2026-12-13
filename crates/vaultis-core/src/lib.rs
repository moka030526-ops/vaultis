//! vaultis-core — the security-critical, headless core of the standalone,
//! offline, two-password encrypted **estate vault**.
//!
//! This crate holds the whole vault implementation: the data model
//! ([`records`]), the partitioned crash-safe on-disk format ([`storage`]), the
//! key derivation + authenticated encryption ([`crypto`]), the editable
//! category lists ([`types`]), the random password generator ([`password`]),
//! and the [`vault::OpenVault`] API that ties them together.
//!
//! It has **no UI and no desktop/OS front-end dependencies** (no egui, arboard,
//! or directories), so the exact same audited code is reused unchanged
//! behind the desktop binaries (the `vaultis` crate) and the mobile FFI (the
//! `vaultis-ffi` crate). The fuzz targets under `fuzz/` link against it
//! directly to hammer the untrusted-input parsers.
//!
//! The crate contains **no `unsafe` code** (enforced crate-wide below); the only
//! privileged operation — locking the derived key's pages out of swap — goes
//! through the `region` crate's safe API.

#![forbid(unsafe_code)]

// `pub` modules are the crate's public API: the desktop front-ends, the mobile FFI
// wrapper, and the fuzz targets all reach into them.
pub mod crypto; // security-critical: key derivation + authenticated encryption
pub mod csv; // plain-CSV export of the record tabs (used by the front-ends' "Export to CSV")
pub mod fault; // crash-safety fault-injection hooks (no-op without the feature)
mod fsutil; // filesystem primitives shared by `storage` and `vault` (bounded reads, fsync, perms)
pub mod merge; // cross-vault "update from another vault" patch/plan types + diff helpers
pub mod password; // random password generator
// Bounded proofs (Kani/CBMC) of the untrusted-input helpers. Compiled ONLY under
// `cargo kani`, so a normal build and a normal `cargo test` never see it.
#[cfg(kani)]
mod proofs;
pub mod records; // the secret records stored in the vault
pub mod storage; // the partitioned, crash-safe on-disk storage engine
pub mod types; // editable category lists / shared data types
pub mod vault; // ties crypto + storage + records into the OpenVault API

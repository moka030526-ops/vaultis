//! Filesystem primitives shared by the storage engine (`storage`) and the vault layer
//! (`vault`): the bounded, no-follow reader every untrusted small file goes through,
//! owner-only directory permissions, a best-effort directory fsync, and the random
//! suffix of every hidden temp file. Each used to be written out separately in both
//! layers, and the reader once more in the desktop crate. One definition each is what
//! keeps their guards from drifting apart.

use std::fs;
use std::io::Read;
use std::path::Path;

use crate::crypto::{self, CryptoError};

/// Read at most `max + 1` bytes from `path` WITHOUT following a final-component symlink;
/// `Ok(None)` if the file holds more than `max` bytes.
///
/// Unlike `fs::read`, which both follows symlinks and allocates without bound, this caps
/// the allocation on the READ itself (the `+ 1` detects an over-size file without ever
/// allocating past the ceiling, even if the file grows after a pre-stat), and refuses a
/// symlinked file at the open. A file swapped for a symlink to `/dev/zero` (stat size 0)
/// can therefore neither be followed nor drive an OOM.
///
/// `O_NOFOLLOW` closes the race at the open itself. Callers' `symlink_metadata` pre-checks
/// are a SEPARATE syscall, a TOCTOU that an attacker who controls the directory (an
/// untrusted import mirror, the vault media) could win by swapping a regular file for a
/// symlink in between, redirecting the read to an arbitrary file (e.g. `/etc/shadow`).
/// On non-unix those pre-checks remain the guard.
///
/// `pub` (re-exported as `vault::read_bounded_nofollow`) so the desktop crate reads its
/// own small local files (`prefs.json`, `last_root.txt`) through this same reader.
pub fn read_bounded_nofollow(path: &Path, max: u64) -> std::io::Result<Option<Vec<u8>>> {
    #[cfg(unix)]
    let f = {
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path)?
    };
    #[cfg(not(unix))]
    let f = fs::File::open(path)?;
    let mut buf = Vec::new();
    f.take(max.saturating_add(1)).read_to_end(&mut buf)?;
    Ok(if buf.len() as u64 > max { None } else { Some(buf) })
}

/// A 16-character lowercase hex string from 8 random bytes: the unique part of every
/// hidden temp file name (`.<name>.<suffix>.tmp`), so two writers never share a temp.
pub(crate) fn rand_suffix() -> Result<String, CryptoError> {
    Ok(crypto::random_bytes::<8>()?.iter().map(|b| format!("{b:02x}")).collect())
}

// Each of these is defined twice: the `#[cfg(unix)]` version is compiled on unix, the
// `#[cfg(not(unix))]` no-op everywhere else, so callers never need to branch.

/// Best-effort owner-only (0700) permissions on a directory; errors are ignored.
/// `pub` (re-exported as `vault::harden_dir`) for the CLI and the GUI.
#[cfg(unix)]
pub fn harden_dir(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = fs::metadata(dir) {
        let mut perms = meta.permissions();
        perms.set_mode(0o700); // owner: read/write/execute; group & others: nothing
        let _ = fs::set_permissions(dir, perms);
    }
}

#[cfg(not(unix))]
pub fn harden_dir(_dir: &Path) {}

/// Best-effort fsync of a directory, which makes a create or rename inside it durable
/// (the entry itself, not just the file's contents). Errors are ignored.
#[cfg(unix)]
pub(crate) fn sync_dir(dir: &Path) {
    if let Ok(f) = fs::File::open(dir) {
        let _ = f.sync_all();
    }
}

#[cfg(not(unix))]
pub(crate) fn sync_dir(_dir: &Path) {}

//! Built-in password generator.
//!
//! Uses the OS CSPRNG (via [`crate::crypto::random_bytes`]) with rejection
//! sampling so character selection has no modulo bias. When the requested
//! length allows, at least one character from every enabled class is
//! guaranteed, then the result is shuffled.

use crate::crypto::{random_bytes, CryptoError};
use zeroize::Zeroizing;

const LOWER: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
const UPPER: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS: &[u8] = b"0123456789";
// Deliberately excludes quotes/backslash/space to stay shell- and form-safe.
const SYMBOLS: &[u8] = b"!@#$%^&*()-_=+[]{};:,.<>?/";

// Upper bound on a generated password's length. Any real password is far shorter;
// this just stops a programmatic caller (the public `GenOptions.length` field has
// no inherent ceiling) from requesting a multi-gigabyte allocation.
const MAX_LENGTH: usize = 4096;

#[derive(Debug, Clone, Copy)]
pub struct GenOptions {
    pub length: usize,
    pub lowercase: bool,
    pub uppercase: bool,
    pub digits: bool,
    pub symbols: bool,
}

impl Default for GenOptions {
    fn default() -> Self {
        GenOptions {
            length: 20,
            lowercase: true,
            uppercase: true,
            digits: true,
            symbols: true,
        }
    }
}

impl GenOptions {
    fn classes(&self) -> Vec<&'static [u8]> {
        let mut v = Vec::new();
        if self.lowercase {
            v.push(LOWER);
        }
        if self.uppercase {
            v.push(UPPER);
        }
        if self.digits {
            v.push(DIGITS);
        }
        if self.symbols {
            v.push(SYMBOLS);
        }
        v
    }
}

#[derive(Debug, thiserror::Error)]
pub enum GenError {
    #[error("at least one character class must be enabled")]
    NoClasses,
    #[error("length must be greater than zero")]
    ZeroLength,
    // Requested length was absurdly large (would allocate gigabytes for no sane
    // reason). Guards the public `GenOptions.length` field against a programmatic
    // caller passing a huge value.
    #[error("length must be at most {MAX_LENGTH}")]
    TooLong,
    #[error(transparent)]
    Random(#[from] CryptoError),
}

/// Draw a uniformly-distributed index in `0..n` from the OS CSPRNG using
/// rejection sampling (no modulo bias). Panics only if `n == 0`.
fn uniform(n: usize) -> Result<usize, CryptoError> {
    debug_assert!(n > 0);
    let n = n as u64;
    // Largest multiple of n that fits in a 64-bit draw; reject anything above it.
    // Drawing only from [0, zone) and then taking `% n` is exactly uniform, because
    // that interval contains a whole number of n-sized blocks. The zone math is done
    // in u128 so `span` (2^64) does not overflow and so `zone` stays > 0 for EVERY
    // n in 1..=u64::MAX — a 64-bit draw never lets the accept zone collapse to 0
    // (which, with a 32-bit draw, made `uniform` spin forever for n > 2^32).
    let span = u128::from(u64::MAX) + 1; // 2^64
    let zone = (span / u128::from(n)) * u128::from(n);
    // `loop { ... }` repeats until an in-range draw returns.
    loop {
        // Read 8 fresh random bytes as a little-endian u64. The trailing `?` is the
        // try operator: on `Err` it returns that error from `uniform` immediately.
        let r = u64::from_le_bytes(random_bytes::<8>()?);
        if u128::from(r) < zone {
            return Ok((r % n) as usize);
        }
        // Otherwise r was in the rejected tail; loop and draw again.
    }
}

/// Generate a password according to `opts`.
pub fn generate(opts: &GenOptions) -> Result<String, GenError> {
    if opts.length == 0 {
        return Err(GenError::ZeroLength);
    }
    if opts.length > MAX_LENGTH {
        return Err(GenError::TooLong);
    }
    let classes = opts.classes();
    if classes.is_empty() {
        return Err(GenError::NoClasses);
    }

    // Mutable byte buffer we'll build the cleartext password into, wrapped in
    // `Zeroizing` so it is WIPED on drop. This matters on the error paths below: any
    // `?` that returns an RNG failure mid-build drops `out` while it already holds a
    // PARTIAL plaintext password — without `Zeroizing` those bytes would be freed to
    // the allocator un-wiped (stranding a secret in freed heap, which the rest of the
    // codebase forbids). Pre-sized to `opts.length` so the pushes never reallocate
    // (a realloc would orphan an un-wiped copy of the partial password).
    let mut out = Zeroizing::new(Vec::<u8>::with_capacity(opts.length));

    // Guarantee one char from each class when there's room.
    if opts.length >= classes.len() {
        for class in &classes {
            out.push(class[uniform(class.len())?]);
        }
    }

    // Fill the remainder from the union of all enabled characters.
    let pool: Vec<u8> = classes.iter().flat_map(|c| c.iter().copied()).collect();
    while out.len() < opts.length {
        out.push(pool[uniform(pool.len())?]);
    }

    // Fisher-Yates shuffle so guaranteed chars aren't stuck at the front.
    for i in (1..out.len()).rev() {
        let j = uniform(i + 1)?;
        out.swap(i, j);
    }

    // All bytes are ASCII from the constant tables, so this is always valid UTF-8.
    // The `expect` cannot fire: every byte came from the ASCII-only tables.
    // Move the bytes OUT of the zeroizing buffer into the returned String (the success
    // path's intended secret, which the caller stores in a ZeroizeOnDrop record field).
    // `mem::take` leaves `out` holding an empty Vec, so its drop wipes nothing extra.
    Ok(String::from_utf8(std::mem::take(&mut *out)).expect("charset is ASCII"))
}

#[cfg(test)]
#[path = "password_tests.rs"]
mod tests;

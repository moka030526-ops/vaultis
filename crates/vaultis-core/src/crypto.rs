//! Cryptographic core for vaultis.
//!
//! Design:
//! - Master password -> 32-byte key via **Argon2id** (memory-hard KDF) with a
//!   random per-vault salt. KDF parameters are stored in the vault header so the
//!   file stays self-describing and we can raise the cost over time.
//! - Vault bytes are encrypted with **XChaCha20-Poly1305** (AEAD). The 24-byte
//!   nonce is random per write; the **entire vault header — magic, version,
//!   Argon2 parameters, salt, AND the nonce — is fed in as associated data**, so
//!   any tampering with it (a cost-parameter downgrade, a swapped salt, a flipped
//!   nonce) is detected by the Poly1305 tag on decrypt. To make that possible the
//!   nonce is generated first and authenticated via [`encrypt_with_nonce`].
//! - The derived [`Key`] zeroizes its bytes on drop.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    Key as ChaChaKey, XChaCha20Poly1305, XNonce,
};
use thiserror::Error;
use zeroize::Zeroize;

pub const SALT_LEN: usize = 16;
pub const NONCE_LEN: usize = 24;
pub const KEY_LEN: usize = 32;

#[derive(Error, Debug)]
pub enum CryptoError {
    #[error("invalid Argon2 parameters")]
    KdfParams,
    #[error("key derivation failed")]
    KdfDerive,
    #[error("encryption failed")]
    Encrypt,
    #[error("decryption failed — wrong password or corrupted vault")]
    Decrypt,
    #[error("OS random source failed: {0}")]
    Random(String),
    #[error("nonce must be {NONCE_LEN} bytes, got {0}")]
    BadNonce(usize),
}

/// Tunable Argon2id cost parameters. Stored in the vault header so an existing
/// vault always decrypts with the parameters it was written with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    /// Memory cost in KiB.
    pub m_cost: u32,
    /// Iterations (time cost).
    pub t_cost: u32,
    /// Degree of parallelism (lanes).
    pub p_cost: u32,
}

impl Default for KdfParams {
    /// OWASP-aligned defaults: 64 MiB, 3 passes, 1 lane. Interactive-friendly on
    /// a laptop while staying expensive for offline cracking.
    fn default() -> Self {
        KdfParams {
            m_cost: 64 * 1024,
            t_cost: 3,
            p_cost: 1,
        }
    }
}

impl KdfParams {
    /// Memory-cost floor (KiB).
    pub const MIN_M_COST: u32 = 8;
    /// Memory-cost ceiling (KiB) = **512 MiB**. The params live in the header and
    /// must be used to DERIVE the key *before* the AEAD tag can reject a tampered
    /// header, so an attacker who rewrites the header (or plants a redundancy
    /// candidate) can force this much memory-hard work per open. The ceiling is set
    /// well below "OOM the process" so a maxed header is a clean error, not a kill —
    /// while staying 8× above the 64 MiB default. (Was 1 GiB; lowered per audit.)
    pub const MAX_M_COST: u32 = 512 * 1024;
    /// Iteration (time-cost) ceiling. Far above the default of 3.
    pub const MAX_T_COST: u32 = 16;
    /// Parallelism (lanes) ceiling.
    pub const MAX_P_COST: u32 = 16;

    /// Reject parameters outside the sane bounds above. Called on BOTH the read path
    /// (`Header::parse`, a pre-derivation DoS guard) AND the write paths
    /// (`create`/`import_tree`) so a vault can never be WRITTEN with params the reader
    /// would later refuse — which would otherwise make it permanently unopenable.
    pub fn validate(&self) -> Result<(), CryptoError> {
        if self.m_cost < Self::MIN_M_COST
            || self.m_cost > Self::MAX_M_COST
            || self.t_cost < 1
            || self.t_cost > Self::MAX_T_COST
            || self.p_cost < 1
            || self.p_cost > Self::MAX_P_COST
            // argon2 ADDITIONALLY requires m_cost >= 8 * p_cost (Params::new returns
            // MemoryTooLittle otherwise). Enforce it here so validate() is the complete,
            // faithful gate for the KDF: a tampered header (e.g. m_cost=8, p_cost=2) then
            // surfaces the precise BadParams rather than an opaque later derive failure.
            // u64 math so the *8 can't overflow (p_cost is capped at 16 above regardless).
            || (self.p_cost as u64) * 8 > self.m_cost as u64
        {
            return Err(CryptoError::KdfParams);
        }
        Ok(())
    }
}

/// Refcounted, per-PAGE memory locking, used by [`Key`] to pin its bytes out of swap.
///
/// A 32-byte key is far smaller than a page, so two live keys routinely land in the SAME
/// page — and the OS lock is per page, not per byte. Holding one `region::LockGuard` per key
/// therefore unlocks a page that another key still lives in, and the second guard's unlock
/// then fails: on Windows `VirtualUnlock` releases the whole range regardless of how many
/// times it was locked, so the later call returns `ERROR_NOT_LOCKED` (158) and
/// `LockGuard::drop`'s `debug_assert!` panics — "unlocking region: … The segment is already
/// unlocked." That is a debug-build crash at exit in any process that derives more than one
/// key, which the chained two-password derivation always does.
///
/// So the count of live secrets per page is tracked here instead, and the OS is asked to
/// lock a page on the FIRST secret in it and to unlock it only when the LAST one goes away.
/// Per-page (rather than per-range) counting is what makes overlapping ranges correct too,
/// for the case of a key that straddles a page boundary.
#[cfg(feature = "mlock")]
mod page_lock {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    /// How many live [`PageLock`]s cover each locked page, keyed by the page's start address.
    /// A page is present iff the OS currently holds a lock on it for us.
    ///
    /// `BTreeMap::new()` and `Mutex::new()` are both `const`, which is what lets this be a
    /// plain `static` with no lazy-initialization machinery. (`HashMap::new` is not const.)
    static LOCKED: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

    /// A live claim on the OS lock for every page covering one secret. Dropping it releases
    /// the claim, and unlocks each page whose last claim just went away.
    pub(super) struct PageLock {
        /// Start addresses of the pages this lock counts for.
        pages: Vec<usize>,
    }

    /// Give up `pages`' claims inside an already-held map guard, unlocking each page that no
    /// live secret needs any more. Shared by `Drop` and by `acquire`'s rollback path so the
    /// "who unlocks" rule exists once.
    fn release(map: &mut BTreeMap<usize, usize>, pages: &mut Vec<usize>, page_size: usize) {
        for start in pages.drain(..) {
            match map.get_mut(&start) {
                // Another secret still lives in this page: keep it locked.
                Some(holders) if *holders > 1 => *holders -= 1,
                // We were the last holder — this is the one and only unlock for this page.
                Some(_) => {
                    map.remove(&start);
                    let _ = region::unlock(start as *const u8, page_size);
                }
                // Not tracked (only reachable if a lock failed after being counted).
                None => {}
            }
        }
    }

    impl PageLock {
        /// Lock the page(s) covering `[address, address + len)`, or `None` when the OS refuses
        /// (e.g. a tight `RLIMIT_MEMLOCK`) — the caller then keeps a usable but unpinned
        /// secret, exactly as before this type existed.
        pub(super) fn acquire(address: *const u8, len: usize) -> Option<PageLock> {
            if len == 0 {
                return None;
            }
            let page_size = region::page::size();
            // `floor`/`ceil` round to page boundaries; `ceil` of an already-aligned address
            // returns it unchanged, so `[start, end)` is exactly the covered pages.
            let start = region::page::floor(address) as usize;
            let end = region::page::ceil(address.wrapping_add(len)) as usize;
            if end <= start {
                return None; // address + len wrapped: nothing sane to lock
            }
            // A poisoned mutex means a panic happened inside this module. Rather than
            // propagate it into a key derivation, give up on locking (best-effort, as ever).
            let mut map = LOCKED.lock().ok()?;
            let mut held: Vec<usize> = Vec::new();
            let mut page = start;
            while page < end {
                match map.get_mut(&page) {
                    // Already locked for another live secret: just count ourselves in.
                    Some(holders) => *holders += 1,
                    None => {
                        // First secret in this page, so take the OS lock. `mem::forget` on the
                        // guard hands its job to us: this module unlocks the page exactly once,
                        // when the last holder is dropped. (Letting the guard drop here is what
                        // caused the double-unlock in the first place.)
                        if region::lock(page as *const u8, page_size).map(std::mem::forget).is_err() {
                            // Partial failure: give back what we took, then report no lock.
                            release(&mut map, &mut held, page_size);
                            return None;
                        }
                        map.insert(page, 1);
                    }
                }
                held.push(page);
                page += page_size;
            }
            Some(PageLock { pages: held })
        }
    }

    impl Drop for PageLock {
        fn drop(&mut self) {
            let page_size = region::page::size();
            // A poisoned mutex leaves the pages locked for the rest of the process. Leaking a
            // lock is harmless (the OS releases it at exit); double-unlocking is not.
            if let Ok(mut map) = LOCKED.lock() {
                release(&mut map, &mut self.pages, page_size);
            }
        }
    }

    /// How many live secrets are counted in the page containing `address` (0 when the page
    /// holds no locked secret). Test-only window onto the refcount, so the "unlock exactly
    /// once, and only when the last holder goes" rule is assertable on every platform — on
    /// Linux a double `munlock` succeeds, so a regression here would ONLY show up as a crash
    /// on Windows, which is precisely the bug this module exists to fix.
    #[cfg(test)]
    pub(super) fn holders_of(address: *const u8) -> usize {
        let start = region::page::floor(address) as usize;
        LOCKED.lock().ok().and_then(|map| map.get(&start).copied()).unwrap_or(0)
    }
}

/// A derived symmetric key. The key bytes live on the heap and their page(s)
/// are **memory-locked** (`mlock` on Unix, `VirtualLock` on Windows) so the OS
/// will not page them to swap, where a plaintext copy could survive on disk
/// (see `docs/DESIGN.md` §9.6). The bytes are wiped, then unlocked, on drop.
pub struct Key {
    // Heap allocation gives the key a stable address that can be memory-locked.
    bytes: Box<[u8; KEY_LEN]>,
    /// Held for its lifetime; releases this key's claim on the page(s) when dropped, which
    /// unlocks them only if no other key still lives there (see [`page_lock`]). `None` if the
    /// OS refused the lock (then the key is still usable, just not swap-protected).
    // Never read: kept only so its cleanup (unlocking the page) runs when `Key` drops.
    // Gated behind the `mlock` feature; absent in the mobile build (no swap budget).
    #[cfg(feature = "mlock")]
    _lock: Option<page_lock::PageLock>,
}

impl Key {
    fn new(bytes: [u8; KEY_LEN]) -> Key {
        let boxed = Box::new(bytes);
        // Pin the page(s) holding the key. Best-effort: a failure (e.g. a tight
        // RLIMIT_MEMLOCK) yields `None`, leaving the key working but unprotected from swap.
        // Goes through `page_lock` rather than `region::lock` directly because several keys
        // share a page and the OS lock is per page — see that module for what went wrong when
        // each key held its own guard.
        // Gated behind `mlock`: in the mobile build there is no lock to take (the
        // OS grants apps no mlock budget), so the field and this call disappear.
        #[cfg(feature = "mlock")]
        let _lock = page_lock::PageLock::acquire(boxed.as_ref().as_ptr(), KEY_LEN);
        Key {
            bytes: boxed,
            #[cfg(feature = "mlock")]
            _lock,
        }
    }

    fn cipher(&self) -> XChaCha20Poly1305 {
        let key = ChaChaKey::from_slice(self.bytes.as_ref());
        XChaCha20Poly1305::new(key)
    }

    /// The raw 32 key bytes. Crate-private: only used to seed the second pass of
    /// the chained two-password derivation (see [`derive_key_chained`]). `k1`
    /// itself is zeroized when dropped at the end of that function.
    pub(crate) fn as_bytes(&self) -> &[u8] {
        self.bytes.as_ref()
    }
}

// Wipe the secret on drop. Fields drop after this body, in declaration order, so
// `bytes` is wiped here and only then does `_lock` unlock the page.
impl Drop for Key {
    fn drop(&mut self) {
        // Wipe before the lock guard drops (which unlocks the page).
        //
        // NOTE: mutation testing flags this `drop` body as an un-killed mutant
        // (replacing it with a no-op still passes the suite). That is an inherent
        // limit, not a gap: confirming a destructor wiped its bytes means reading
        // memory after the value is gone, which is use-after-free — undefined
        // behavior, and impossible here since the crate is `#![forbid(unsafe_code)]`.
        // The behavior is exercised (keys are dropped throughout the tests) and the
        // zeroize call is a well-reviewed one-liner; see DESIGN §9.6.
        self.bytes[..].zeroize();
    }
}

/// Fill a fresh `[u8; N]` from the operating-system CSPRNG.
pub fn random_bytes<const N: usize>() -> Result<[u8; N], CryptoError> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).map_err(|e| CryptoError::Random(e.to_string()))?;
    Ok(buf)
}

/// Derive the vault key from a master password + salt under the given parameters.
pub fn derive_key(
    password: &[u8],
    salt: &[u8],
    params: &KdfParams,
) -> Result<Key, CryptoError> {
    let argon = Argon2::new(
        Algorithm::Argon2id,
        Version::V0x13,
        Params::new(params.m_cost, params.t_cost, params.p_cost, Some(KEY_LEN))
            .map_err(|_| CryptoError::KdfParams)?,
    );
    let mut key = [0u8; KEY_LEN];
    argon
        .hash_password_into(password, salt, &mut key)
        .map_err(|_| CryptoError::KdfDerive)?;
    // `key` is `Copy`, so the bytes copied into `Key` leave a copy in this local
    // buffer too; wipe it explicitly (the copy inside `Key` is what we return).
    let derived = Key::new(key);
    key.zeroize();
    Ok(derived)
}

/// Derive the vault key from **two** passwords entered sequentially (req. 9).
///
/// The derivation is chained so both secrets are required and neither can be
/// verified independently of the other:
/// ```text
///   k1  = Argon2id(pw1, salt1, params)   // 32 bytes
///   key = Argon2id(pw2, salt = k1, params)
/// ```
/// `k1` is dropped (and thus zeroized) when this function returns. `salt1` is
/// the random per-vault salt stored in the file header. See `docs/DESIGN.md`
/// §5.2 for the security rationale and caveats.
pub fn derive_key_chained(
    pw1: &[u8],
    pw2: &[u8],
    salt1: &[u8],
    params: &KdfParams,
) -> Result<Key, CryptoError> {
    // `k1` is a `Key`, so the intermediate key is wiped when this function returns.
    let k1 = derive_key(pw1, salt1, params)?;
    // k1's 32 bytes (>= Argon2's 8-byte minimum) become the salt of the 2nd pass.
    derive_key(pw2, k1.as_bytes(), params)
}

/// Encrypt `plaintext` with a freshly generated nonce, binding `aad` into the
/// authentication tag. Returns `(nonce, ciphertext)`. Used for the document
/// archive, whose nonce is stored alongside the ciphertext and bound implicitly
/// (the AAD there is the vault-instance id).
pub fn encrypt(
    key: &Key,
    plaintext: &[u8],
    aad: &[u8],
) -> Result<([u8; NONCE_LEN], Vec<u8>), CryptoError> {
    let nonce_bytes = random_bytes::<NONCE_LEN>()?;
    encrypt_with_nonce(key, &nonce_bytes, plaintext, aad).map(|ct| (nonce_bytes, ct))
}

/// Encrypt `plaintext` under a **caller-supplied** nonce, binding `aad` into the
/// authentication tag. This lets the caller place the nonce into the header and
/// then authenticate that whole header (nonce included) as `aad` — closing any
/// gap for an undetected nonce/salt/parameter swap. The caller must supply a
/// fresh, unique nonce per encryption (we always pass a random one).
// The fixed-size nonce makes a wrong length impossible here; `decrypt` below takes a
// slice and checks the length itself.
pub fn encrypt_with_nonce(
    key: &Key,
    nonce: &[u8; NONCE_LEN],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let xnonce = XNonce::from_slice(nonce);
    key.cipher()
        .encrypt(xnonce, Payload { msg: plaintext, aad })
        .map_err(|_| CryptoError::Encrypt)
}

/// Decrypt `ciphertext`, verifying the tag against `aad`. Returns the plaintext
/// or [`CryptoError::Decrypt`] for a wrong password / corrupted or tampered file.
pub fn decrypt(
    key: &Key,
    nonce: &[u8],
    ciphertext: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    // Reject a wrong-length nonce with an error instead of panicking in `from_slice`.
    if nonce.len() != NONCE_LEN {
        return Err(CryptoError::BadNonce(nonce.len()));
    }
    let nonce = XNonce::from_slice(nonce);
    key.cipher()
        // Verifies the Poly1305 tag over ciphertext+aad; any mismatch (wrong
        // password, tampering) becomes `CryptoError::Decrypt`.
        .decrypt(nonce, Payload { msg: ciphertext, aad })
        .map_err(|_| CryptoError::Decrypt)
}

#[cfg(test)]
#[path = "crypto_tests.rs"]
mod tests;

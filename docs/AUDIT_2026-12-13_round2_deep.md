# Deep Audit — 2026-12-13, round 2

The [`deep-audit`](../.claude/skills/deep-audit/SKILL.md) pass on the same change as
[`AUDIT_2026-12-13_round2.md`](AUDIT_2026-12-13_round2.md). That change shares duplicated
helpers, deletes dead code and the retired migration, makes the tests faster, and removes
tutorial comments (`6111f25`, `afef0d6`, `6d76aca`, `ec033ff` on `b1a8bf8`). This report asks
whether the **standing claims still hold** after it. Two parts of the change bear on those
claims directly. Every bounded read of an attacker-writable file now goes through one new
function. And the dev profile, which is the one the sanitizers and the residue test build
under, now optimizes, so it is a change to the instrument as well as to the code.

**Threat model:** unchanged from [`THREAT_MODEL.md`](THREAT_MODEL.md). An attacker already
running as the user with the vault unlocked is out of scope, so the memory measurements below
concern *secret lifetime*, not a new way in.

**Result: no finding.** Every claim checked this morning holds at the same strength. The
sanitizers report nothing, the header parser's bounded proof still succeeds, and the
record-field residue is still 0 after every drop under all three allocators. One number did
move: **ASan's master-password count at the KDF stage went from 3 to 2.** This is the trap
rule 4 of the skill describes, a number improving in the same step as a change to the
instrument, so it got its own control. The identical code built at the old opt-level 0
gives 3 again, along with this morning's exact `hold` count. The drop comes from the
optimizer, not from the code, and D-1 is unchanged. `HARDENING.md` now records that the count
depends on the build profile. The reproducible-build and binary-hardening checks were
deferred to the next change, which removes one of the two binaries (see *Not run*).

---

## Claims verified

| Claim | How it was verified this round | Strength |
|---|---|---|
| Record secrets are wiped on drop | `memory_residue.rs`, record-field sentinel, under a normal allocator (dev and release builds), ASan and TSan | **observed**: 0 copies at every dropped stage under all of them; the live control finds 2 under all of them |
| No stage after the KDF retains the master password | same test | **observed**: every dropped stage equals the KDF stage's own count (normal 0, ASan 2, TSan 0) |
| `Header::parse` never panics on hostile bytes | Kani 0.68.0 / CBMC 6.11.0, `header_parse_never_panics_on_short_hostile_input` | **proved** for every input of 0–32 bytes, in both build profiles: new dev profile, **0 of 403** checks failed (10 unreachable), 14.7 s; opt-level 0, **0 of 439** failed (10 unreachable), 9.2 s, the same count as this morning. The optimizer removes the 36 checks it can prove redundant before Kani sees the code |
| The `doc_*` path helpers keep their invariants | not run with Kani this round (see *Not run*) | **sampled**: the `doc_paths` fuzz target, 1,727,834 executions, 0 crash artifacts |
| The parsers never panic on hostile input | 6 fuzz targets, 120 s each | **sampled**: 73,795,682 executions, 0 crash artifacts |
| No data races | ThreadSanitizer, core suite, `-Zbuild-std`; the desktop's `#[ignore]`d accept-loop reproducer | **observed**: 417 unit + 15 integration tests, 0 race reports (404 s); the reproducer, 0 reports |
| No memory errors or leaks | ASan + LSan, core suite, `-Zbuild-std` | **observed**: 417 unit + 15 integration tests, 0 reports (230 s) |
| The crate contains no `unsafe` | `cargo geiger`, from `crates/vaultis-core` | **observed**: `vaultis-core 0/0` in every category; `#![forbid(unsafe_code)]`, and the new `fsutil` module uses only `OpenOptionsExt::custom_flags`. geiger exits 1 on 10 "never scanned" warnings, all non-code: six dependencies' `README.md` (included as crate docs) and four build-script `private.rs` files under `OUT_DIR` (`serde`, `serde_core`, `serde_json`, `thiserror`) |
| No unused dependencies | `cargo machete` | **observed**: none |
| The build is reproducible from source | deferred to the next change | — |

The core suite is 10 tests smaller than this morning's 427 + 15. That is exactly the deleted
migration's 9 tests and `is_compact_utc`'s 1. The sanitizer runs took the tree before
`ec033ff` moved one test into core.

The suites also ran 3–4 times faster than this morning (ASan 934 s → 230 s, TSan 1,326 s →
404 s). That is the opt-level change working as intended, here inside the sanitizer builds.

---

## The memory-residue measurements

| stage | normal (dev) | normal (release) | ASan | ASan at opt-level 0 (control) | TSan |
|---|---:|---:|---:|---:|---:|
| `none` (control: must be 0) | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| `hold` (control: must be > 0) | 1 / 2 | 1 / 2 | **3 / 2** | **4 / 2** | 1 / 2 |
| `kdf` | 0 / 0 | 0 / 0 | **2 / 0** | **3 / 0** | 0 / 0 |
| `create` | 0 / 0 | 0 / 0 | 2 / 0 | 3 / 0 | 0 / 0 |
| `record` | 0 / 0 | 0 / 0 | 2 / 0 | 3 / 0 | 0 / 0 |
| `drop` | 0 / 0 | 0 / 0 | 2 / 0 | 3 / 0 | 0 / 0 |

(master-password / record-field copies. Bytes scanned per mode: ~1.7 MB normal, ~336 MB ASan,
~202 MB TSan. Default sanitizer options throughout. ASan 253 s, ASan control 549 s, TSan 256 s.)

**The control.** The ASan column fell by one copy at `hold` and at every dropped stage. The
change touched neither `crypto.rs` nor the residue test, and `argon2` is the same version. But
it did change the build profile those runs compile under. The column marked *control* is the
same commit built with `--config 'profile.dev.opt-level=0' --config
'profile.dev.package."*".opt-level=0'`, the profile this morning's run used. It reproduces this
morning's ASan column exactly. The one-copy difference therefore belongs to the optimizer,
which keeps one fewer intermediate copy, and not to any code change. **D-1 is not fixed and
not smaller.** In a shipped build, the normal-allocator columns are what an attacker would
face, and they are unchanged at 0.

The normal and TSan columns match this morning's cell for cell.

**Accepted residual updated.** `HARDENING.md`'s D-1 entry said "three plaintext copies" with
no build profile attached. It now says the count was measured at opt-level 0, is 2 under the
dev profile from this change on, and that a change in this number alone is not evidence of a
fix.

---

## Not run, or inconclusive

* **The reproducible build and the binary hardening (`readelf`).** Deferred, not skipped. While
  this round was running, the user asked for the console `vaultis` binary to be removed. That
  change follows immediately and alters the binary set these checks hash and inspect, so they
  run once, on its commit. This change's release binaries were not hashed. Nothing in it
  touches `[profile.release]`, the build scripts or the linker settings.
* **The three `doc_*` Kani harnesses were not run.** None has terminated in any of the three
  previous rounds (July, October, this morning), the last one stopped near 20 GB of memory.
  This change leaves `doc_slug`, `doc_filename`, `doc_upload_dir` and `proofs.rs` unchanged:
  the code-token check covers `doc_paths.rs`, whose only code change is the deletion of
  `is_compact_utc`, which none of the three calls. These properties stay **sampled**, as
  before.
* **R-7 / A-15 (egui `TextEdit` undo snapshots, the font galley) remain unobserved**, for the
  reason given this morning: the residue harness lives in `vaultis-core`, which has no egui.
* **The desktop crate was not run under the sanitizers as a whole.** Only its race reproducer
  was, under TSan.
* **Miri, loom, `cargo vet`, the Windows PE hardening flags**: not run, for the reasons given in
  July.

---

## Reproduction appendix

```bash
# Memory residue: normal (dev and release), then each sanitizer in its own target dir
cargo test -p vaultis-core --test memory_residue -- --nocapture
cargo test -p vaultis-core --release --test memory_residue -- --nocapture
for san in address thread; do
  CARGO_TARGET_DIR=.audit/t-$san RUSTFLAGS="-Zsanitizer=$san" RUSTDOCFLAGS="-Zsanitizer=$san" \
    cargo +nightly test -p vaultis-core -Zbuild-std --target x86_64-unknown-linux-gnu \
    --test memory_residue -- --nocapture
done
# The control: the same ASan run at the pre-change opt-level
CARGO_TARGET_DIR=.audit/t-address-o0 RUSTFLAGS="-Zsanitizer=address" RUSTDOCFLAGS="-Zsanitizer=address" \
  cargo +nightly test --config 'profile.dev.opt-level=0' --config 'profile.dev.package."*".opt-level=0' \
  -p vaultis-core -Zbuild-std --target x86_64-unknown-linux-gnu --test memory_residue -- --nocapture

# Whole core suite under each sanitizer (the same two target dirs)
CARGO_TARGET_DIR=.audit/t-address RUSTFLAGS="-Zsanitizer=address" RUSTDOCFLAGS="-Zsanitizer=address" \
  cargo +nightly test -p vaultis-core -Zbuild-std --target x86_64-unknown-linux-gnu
CARGO_TARGET_DIR=.audit/t-thread  RUSTFLAGS="-Zsanitizer=thread"  RUSTDOCFLAGS="-Zsanitizer=thread" \
  cargo +nightly test -p vaultis-core -Zbuild-std --target x86_64-unknown-linux-gnu
CARGO_TARGET_DIR=.audit/t-thread-desktop RUSTFLAGS=-Zsanitizer=thread cargo +nightly test -p vaultis \
  -Zbuild-std --target x86_64-unknown-linux-gnu --lib \
  single_instance::tests::focus_accept_thread_is_race_free -- --ignored --nocapture

# Kani, from crates/vaultis-core, in both profiles; never pipe through head
env -u CARGO -u RUSTUP_TOOLCHAIN cargo kani --harness header_parse_never_panics_on_short_hostile_input > kani.log 2>&1
CARGO_PROFILE_DEV_OPT_LEVEL=0 env -u CARGO -u RUSTUP_TOOLCHAIN cargo kani --target-dir ../../.audit/t-kani-o0 \
  --harness header_parse_never_panics_on_short_hostile_input > kani-o0.log 2>&1

# Dependency trust
cargo machete
cd crates/vaultis-core && CARGO_TARGET_DIR=../../.audit/t-geiger cargo geiger
```

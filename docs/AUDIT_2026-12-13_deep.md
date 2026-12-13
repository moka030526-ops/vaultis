# Deep Audit — 2026-12-13

The third run of the [`deep-audit`](../.claude/skills/deep-audit/SKILL.md) skill, on the same
change as [`AUDIT_2026-12-13.md`](AUDIT_2026-12-13.md): a new field inside the encrypted body,
`Vault::last_updated_at` (`4fb3123`), and nine dependency updates (`4241215`), on top of
`7c3bb4c` (v0.6.2). That report asks *"what did the change break?"*. This one asks whether the
**standing claims still hold** after the change. Among the updated crates is `serde_json`,
which parses every decrypted vault body.

**Threat model:** unchanged from [`THREAT_MODEL.md`](THREAT_MODEL.md). As in every round, an
attacker already running as the user with the vault unlocked is out of scope, so everything
below about process memory concerns *secret lifetime*, not a new way in.

**Result: no new finding in the product.** Every standing claim verified in October was
re-verified at the same strength. The memory-residue counts match October's under all three
allocators, the release commit (`f7532c2`) builds byte-for-byte reproducibly at a different
path, and the sanitizers report nothing across the core suite and the desktop's race
reproducer. The three `doc_*` Kani harnesses again **did not terminate**; one had to be stopped
as it neared the machine's memory limit. That is a bound on the instrument, not a
counterexample (see *Not run*).
One procedural gap from October is closed: the sanitizer doctest builds now pass
`RUSTDOCFLAGS`, so they no longer fail with `mixing -Zsanitizer`.

---

## Claims verified

| Claim | How it was verified this round | Strength |
|---|---|---|
| Record secrets are wiped on drop | `memory_residue.rs`, record-field sentinel, under a normal allocator, ASan **and** TSan | **observed**: 0 copies at every dropped stage under all three, with the live control finding 2 under all three |
| No stage after the KDF retains the master password | same test | **observed**: dropped-stage counts constant at the KDF's own value (0 normal, 3 ASan, 0 TSan), as in October |
| `Header::parse` never panics on hostile bytes | Kani 0.68.0 / CBMC 6.11.0, `header_parse_never_panics_on_short_hostile_input` | **proved** for every input of 0–32 bytes (`unwind(4)`): `VERIFICATION:- SUCCESSFUL`, 0 of 439 checks failed (10 unreachable), 10.3 s. October counted 485 checks on an earlier Kani; the parser (`vault/vault_file.rs`) and the harness are byte-identical to October's, so the difference is in the tool's instrumentation |
| The `doc_*` path helpers keep their invariants | Kani, three harnesses, 20-minute cap each | **not proved**: none terminated (see *Not run*). **Sampled** instead by the `doc_paths` fuzz target: 2,887,494 executions, 0 crash artifacts |
| The parsers never panic on hostile input | 6 fuzz targets, all at once: 300 s each before the update, 60 s each after it | **sampled**: 150,835,583 + 13,583,496 executions, 0 crash artifacts |
| The build is reproducible from source | the release commit `f7532c2`: release build; `cargo clean --release` and rebuild at the same path; build of its `git archive` at a **different path** with a different target directory | **observed**: SHA-256 identical across all three, for both binaries |
| No data races | ThreadSanitizer, core suite, `-Zbuild-std`; and the desktop's `#[ignore]`d accept-loop reproducer | **observed**: 427 unit + 15 integration tests, 0 race reports (1,326 s); the reproducer (4 threads × 50 connections against 400 repaints of the same `egui::Context`), 0 reports |
| No memory errors / leaks | ASan + LSan, core suite, `-Zbuild-std` | **observed**: 427 unit + 15 integration tests, 0 reports (934 s) |
| The crate contains no `unsafe` | `cargo geiger`, from `crates/vaultis-core` | **observed**: `vaultis-core 0/0` in every category, `#![forbid(unsafe_code)]`. geiger itself exits 1, on 10 parse warnings that are all `uniffi_bindgen` template files (not Rust) |
| No unused dependencies | `cargo machete` | **observed**: none |
| The audited core's public API changed only by the new field | `cargo public-api` on this tree and on a `v0.6.2` worktree, diffed | **observed**: `vaultis-core` gains exactly `pub vaultis_core::records::Vault::last_updated_at: i64` and nothing else; `vaultis-ffi` identical |

**Binary hardening** (both release binaries of `f7532c2`, unchanged from October): **PIE**
(`Type: DYN`, `FLAGS_1: NOW PIE`), **full RELRO** (`GNU_RELRO` + `BIND_NOW`), **non-executable
stack** (`GNU_STACK RW`), stripped (no `.symtab`). Stack canaries are absent, which is Rust's
default and inconclusive rather than a finding.

**Reproducible-build hashes** (release commit `f7532c2`, all three builds):

| binary | SHA-256 |
|---|---|
| `vaultis` | `ef8f7f3fdde22b39752f8b9e948d165a71831b40f54d051f92513ce3a27a144b` |
| `vaultis-gui` | `fa26be3750ed00bba8eaaf927b2afb21fffc1dbf5cacc8b7032512d4d7c4c4d7` |

These are local hashes from this machine's toolchain (Rust 1.100.1), not the hashes of the
binaries CI publishes, which are built by a different toolchain on different runners.

---

## The memory-residue measurements

| stage | normal | ASan | TSan |
|---|---:|---:|---:|
| `none` (control: must be 0) | 0 / 0 | 0 / 0 | 0 / 0 |
| `hold` (control: must be > 0) | 1 / 2 | **4 / 2** | 1 / 2 |
| `kdf` | 0 / 0 | 3 / 0 | 0 / 0 |
| `create` | 0 / 0 | 3 / 0 | 0 / 0 |
| `record` | 0 / 0 | 3 / 0 | 0 / 0 |
| `drop` | 0 / 0 | 3 / 0 | 0 / 0 |

(master-password / record-field copies. Bytes scanned per mode: ~1.7 MB normal, ~336 MB
ASan, ~203 MB TSan. ASan run 455 s, TSan run 816 s. Default sanitizer options throughout.)

**Every cell matches October.** The new field is a timestamp, not a secret, and the
dependency update leaves the KDF path alone: `crypto.rs` is untouched and `argon2` is the
same version. So D-1 is unchanged: 3 master-password copies under ASan, all from the `kdf`
stage, none added by any later stage. TSan still shows 0 at the `kdf` stage, as it did in
October; as recorded then, that is one instrument not observing D-1, **not evidence of a
fix**. `HARDENING.md`'s D-1 entry stays as written.

---

## Not run, or inconclusive

* **None of the three `doc_*` Kani harnesses terminated** (each at `unwind(16)` over 3
  arbitrary `char`s, as in July and October):
  * `doc_filename_invariants…` and `doc_upload_dir_can_never_traverse…` hit Kani's 20-minute
    `--harness-timeout` (1,219 s and 1,221 s of wall time) **still in symbolic execution**,
    with 160 and 58 `Not unwinding loop` reports (`memchr`, `memcmp`, `str` pattern search,
    `any_char_string`).
  * `doc_slug_invariants…` finished symbolic execution (415 s; 41,034 VCCs, 15,061 after
    simplification) and then grew in propositional reduction at about 10 GB a minute. **It was
    stopped by hand at about 20 GB**, 9.5 minutes in, on a 31 GB machine with no swap, before
    the kernel's OOM killer could take the sanitizer runs sharing the machine with it. Its
    `VERIFICATION:- FAILED` line reads `CBMC failed with status 15`: that is the SIGTERM, not a
    counterexample. It had also already hit its unwind bound 4 times (`any_char_string`, a
    `Chars::all` fold, both loops in `doc_slug`), so even a finished run would have failed on
    unwinding assertions rather than on a property.

  **Not a pass, and not a counterexample.** These properties stay **sampled**, as in October.
* **R-7 / A-15 (egui `TextEdit` undo snapshots, the font galley) are still unobserved.**
  Measuring them needs a residue child mode that drives the GUI; the harness lives in
  `vaultis-core`, which has no egui. Not attempted, as in October.
* **The desktop crate was not run under the sanitizers as a whole.** Only its one race
  reproducer was, under TSan. The rest of its suite (GUI state, the CLI) is not instrumented.
* **Miri, loom, `cargo vet`, the Windows PE hardening flags**: not run, for the reasons given
  in July (no `unsafe` to reach; `flock` is the wrong shape for loom; no curated trust store;
  no Windows artifact).

## Reproduction appendix

```bash
# Memory residue (normal, ASan, TSan). One target dir per sanitizer; RUSTDOCFLAGS matching
# RUSTFLAGS, so the doctest build no longer fails with "mixing -Zsanitizer" (see October)
cargo test -p vaultis-core --test memory_residue -- --nocapture
for san in address thread; do
  CARGO_TARGET_DIR=.audit/t-$san RUSTFLAGS="-Zsanitizer=$san" RUSTDOCFLAGS="-Zsanitizer=$san" \
    cargo +nightly test -p vaultis-core -Zbuild-std --target x86_64-unknown-linux-gnu \
    --test memory_residue -- --nocapture &
done; wait

# Whole core suite under each sanitizer (the same two target dirs; both can run at once)
CARGO_TARGET_DIR=.audit/t-address RUSTFLAGS="-Zsanitizer=address" RUSTDOCFLAGS="-Zsanitizer=address" \
  cargo +nightly test -p vaultis-core -Zbuild-std --target x86_64-unknown-linux-gnu
CARGO_TARGET_DIR=.audit/t-thread  RUSTFLAGS="-Zsanitizer=thread"  RUSTDOCFLAGS="-Zsanitizer=thread" \
  cargo +nightly test -p vaultis-core -Zbuild-std --target x86_64-unknown-linux-gnu

# The desktop's accept-loop race reproducer (see its doc comment)
CARGO_TARGET_DIR=.audit/t-thread-desktop RUSTFLAGS=-Zsanitizer=thread cargo +nightly test -p vaultis \
  -Zbuild-std --target x86_64-unknown-linux-gnu --lib \
  single_instance::tests::focus_accept_thread_is_race_free -- --ignored --nocapture

# Kani, from crates/vaultis-core. One target dir per harness, so all three run at once;
# never pipe through head
for h in doc_slug_invariants_hold_for_every_short_input doc_filename_invariants_hold_for_every_short_input \
         doc_upload_dir_can_never_traverse_out_of_its_prefix; do
  env -u CARGO -u RUSTUP_TOOLCHAIN cargo kani --target-dir ../../.audit/t-kani-$h \
    -Z unstable-options --harness-timeout 20m --harness $h > kani-$h.log 2>&1 &
done; wait
env -u CARGO -u RUSTUP_TOOLCHAIN cargo kani --harness header_parse_never_panics_on_short_hostile_input > kani.log 2>&1

# Reproducible build, on the release commit: same path twice, then its archive elsewhere
cargo build --release -p vaultis --bins && sha256sum target/release/vaultis{,-gui}
cargo clean --release && cargo build --release -p vaultis --bins && sha256sum target/release/vaultis{,-gui}
mkdir /elsewhere && git archive f7532c2 | tar -x -C /elsewhere
(cd /elsewhere && CARGO_TARGET_DIR=/elsewhere-target cargo build --release -p vaultis --bins)

# Hardening and dependency trust
readelf -hlWd target/release/vaultis
cargo machete
cd crates/vaultis-core && cargo geiger
cargo public-api -p vaultis-core > new.txt     # and in a `git worktree add … v0.6.2`, then diff
```

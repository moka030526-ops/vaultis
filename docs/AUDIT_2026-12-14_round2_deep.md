# Deep Audit — 2026-12-14, round 2: the fixes after 0.8.0

The [`deep-audit`](../.claude/skills/deep-audit/SKILL.md) pass for
[`AUDIT_2026-12-14_round2.md`](AUDIT_2026-12-14_round2.md). Two trees were measured:

* **`7c21dfc`**, after the L-1, L-2 and installer fixes. These change no Rust source, and
  the new compiler flags apply to the Windows MSVC target only. The standing claims were
  measured again with round 4's commands, to confirm that.
* **`bec953a`**, after the icon and the application ID. The core crate and both lockfiles
  are unchanged from `7c21dfc`, so the core's measurements carry over to it. The desktop
  crate's tests, its race reproducer and the build were run again.

**Threat model:** unchanged from [`THREAT_MODEL.md`](THREAT_MODEL.md).

**Result: every standing claim measures as in round 4.**

* **Memory residue:** the same counts in every cell, under all four configurations.
* **Sanitizers:** nothing reported, on the core suite or the race reproducer.
* **The header proof:** still holds.
* **Fuzzing:** no crash in 148 million more executions.

New this round:

* **The Windows program has Control Flow Guard.** It has a 5,070-function table, and
  `GuardFlags` include the table and long-jump flags.
* **The Windows program is reproducible across CI runs.** That holds at both trees, with
  the icon inside at `bec953a`.
* **The Linux program is reproducible at `bec953a`.** Its bytes moved, because the desktop
  crate now has a build script and new code, but three local builds and two CI runs each
  agree.

---

## Claims verified

| Claim | How it was verified this round | Strength |
|---|---|---|
| Record secrets are wiped on drop | `memory_residue.rs` at `7c21dfc`, record-field sentinel: normal allocator (dev and release), ASan, TSan | **observed**: 0 copies at every dropped stage under all four; the live control finds 2 under all four |
| No stage after the KDF retains the master password | same test | **observed**: every dropped stage equals the KDF stage's count (normal 0, ASan 2, TSan 0), as in rounds 2 to 4 |
| `Header::parse` never panics on hostile bytes | Kani 0.68.0, `header_parse_never_panics_on_short_hostile_input` | **proved** for every input of 0–32 bytes: `VERIFICATION:- SUCCESSFUL`, **0 of 403** checks failed (10 unreachable), 3.8 s |
| The parsers never panic on hostile input | 6 fuzz targets, 120 s each, at `7c21dfc` | **sampled**: 148,072,691 executions, 0 crash artifacts |
| No data races | ThreadSanitizer: the core suite at `7c21dfc`; the desktop's accept-loop reproducer at `7c21dfc` and `bec953a` | **observed**: 412 tests, 0 reports; the reproducer, 0 reports both times |
| No memory errors or leaks | ASan + LSan, core suite, `-Zbuild-std`, at `7c21dfc` | **observed**: 412 tests, 0 reports |
| The core contains no `unsafe` | `cargo geiger`, from `crates/vaultis-core` | **observed**: `vaultis-core 0.8.0` 0/0, `#![forbid(unsafe_code)]`; exit 1 on the same 10 "never scanned" warnings as rounds 3 and 4 |
| No unused dependencies | `cargo machete` | **observed**: none |
| The Linux build is reproducible from source | three builds each: in `target/`, in a fresh target directory, and from `git archive` at another path | **observed**: `7c21dfc` gives round 4's `d001bf35…` three times, so the Windows-only flags reach no Linux byte; `bec953a` gives `3fa72973…` three times |
| CI builds the same Linux program twice | two release dry runs per tree | **observed**: `7c21dfc`: `471ccb4a…` twice, identical to the published 0.8.0's; `bec953a`: `30d7a25d…` twice |
| CI builds the same Windows program twice | two release dry runs per tree | **observed**: `7c21dfc`: `ad8a36c0…` twice; `bec953a`: `aa3b3428…` twice, icon included. Round 4 measured 20 bytes of difference (L-2) |
| The Windows program is hardened | `scripts/check-windows-exe.ps1` and `pefile` 2024.8.26, on the dry runs' programs | **observed**: GUI subsystem; `DllCharacteristics 0xc160` (ASLR with high entropy, DEP, CFG); `GuardFlags 0x10017500`; 5,070 functions in the CFG table; REPRO debug entry; the same 18 system-DLL imports as 0.8.0 |
| The Windows program carries the vaultis icon | `pefile`: the icon group and images, rebuilt into an `.ico` | **observed**: byte-identical to `packaging/icons/vaultis-locked.ico`, six images |
| The Linux package runs on glibc 2.35 | `objdump -T` on the `bec953a` CI program | **observed**: highest symbol `GLIBC_2.35`; PIE, full RELRO, non-executable stack, stripped |
| Two CI builds of the Mac program differ only in their signatures | two release dry runs per tree | **observed**: 62 differing bytes at `7c21dfc` and 64 at `bec953a`, all inside the code signatures |

---

## The memory-residue measurements

Hits are *master-password / record-field*, across the child's anonymous memory, at
`7c21dfc`.

| stage | normal (dev) | normal (release) | ASan | TSan |
|---|---:|---:|---:|---:|
| `none` (control: must be 0) | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| `hold` (control: must be > 0) | 1 / 2 | 1 / 2 | 3 / 2 | 1 / 2 |
| `kdf` | 0 / 0 | 0 / 0 | 2 / 0 | 0 / 0 |
| `create` | 0 / 0 | 0 / 0 | 2 / 0 | 0 / 0 |
| `record` | 0 / 0 | 0 / 0 | 2 / 0 | 0 / 0 |
| `drop` | 0 / 0 | 0 / 0 | 2 / 0 | 0 / 0 |

Every cell equals rounds 3 and 4. ASan's 2 copies from the KDF stage on are the accepted
residual D-1. The scan covered 1.6–1.7 MB of anonymous memory under the normal allocator,
334–336 MB under ASan and 201–203 MB under TSan.

---

## The Linux program's bytes, explained

At `bec953a` the Linux program differs from round 4's, for two reasons:

* **The build script.** The desktop crate gained one, and on Linux it only prints
  `rerun-if-changed`. A build with an empty `fn main() {}` build script gives the same
  program as the icon script (`14041bdd…`). The bytes move because cargo hashes a crate
  that has a build script differently, which reorders code without changing it; the icon
  code itself contributes nothing.
* **The application ID**, a real code change.

The result is reproducible: three local builds and two CI runs each agree. The binary
still names 765 registry paths and nothing of this machine.

---

## Accepted residuals and stale claims

* D-1, ASan's two master-password copies from the KDF stage on, is unchanged.
* The CFG bound, newly recorded in `HARDENING.md` §7: Rust's prebuilt standard library is
  not instrumented, so calls inside it go unchecked.
* `DESIGN.md` §9.15 said the Windows program differs between builds. For releases after
  0.8.0 it no longer does, and the section now says so.

---

## Not run

* **The three `doc_*` Kani harnesses**, as in every round since round 1. The `doc_paths`
  fuzz target samples the same properties: 3,959,566 executions this round.
* **The desktop crate under the sanitizers as a whole.** Only its race reproducer ran.
* **The core's measurements at `bec953a`.** The core and lockfiles are unchanged from
  `7c21dfc`, where they ran.
* **Any run of the CFG build under a debugger, or with Narrator.** The owner's run, CI's
  `--help` and the release job's vault seeding are the runtime evidence.
* **The power-loss run** (`tests/dmflakey_powerloss.sh`) needs root.
* **The release commit `4b41386`.** It changes version numbers and the changelog only.
  None of this document's measurements were repeated on it; the test matrix, the
  upgrade check and CI ran on it ([round 2](AUDIT_2026-12-14_round2.md)).

---

## Reproduction appendix

```bash
# the standing claims: round 4's commands, unchanged (AUDIT_2026-12-14_deep.md)
cargo test -p vaultis-core --test memory_residue -- --nocapture
cargo test -p vaultis-core --release --test memory_residue -- --nocapture
CARGO_TARGET_DIR=.audit/t-address RUSTFLAGS=-Zsanitizer=address RUSTDOCFLAGS=-Zsanitizer=address \
  cargo +nightly test -p vaultis-core -Zbuild-std --target x86_64-unknown-linux-gnu
CARGO_TARGET_DIR=.audit/t-thread RUSTFLAGS=-Zsanitizer=thread RUSTDOCFLAGS=-Zsanitizer=thread \
  cargo +nightly test -p vaultis-core -Zbuild-std --target x86_64-unknown-linux-gnu
(cd crates/vaultis-core && env -u CARGO -u RUSTUP_TOOLCHAIN \
  cargo kani --harness header_parse_never_panics_on_short_hostile_input)
for t in parse_header parse_frame parse_manifest scan_volume doc_paths merge_from; do
  cargo +nightly fuzz run "$t" -- -max_total_time=120 -print_final_stats=1; done

# the empty-build-script control: same tree, `fn main() {}` as build.rs, its own target dir
git worktree add --detach /elsewhere/src HEAD
printf 'fn main() {}\n' > /elsewhere/src/crates/vaultis-desktop/build.rs
(cd /elsewhere/src && CARGO_TARGET_DIR=/elsewhere/target cargo build --release -p vaultis --bins)

# the Windows program: protections, icon, identity across two runs
pwsh scripts/check-windows-exe.ps1 x1/vaultis-gui.exe
cmp x1/vaultis-gui.exe x2/vaultis-gui.exe
```

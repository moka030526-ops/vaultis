# Deep Audit — 2026-12-14: the 0.8.0 release

The [`deep-audit`](../.claude/skills/deep-audit/SKILL.md) pass for the same release as
[`AUDIT_2026-12-14.md`](AUDIT_2026-12-14.md). Since round 3 the Rust code has changed in
string literals and its version number only. So the standing claims are measured again on
the release tree, `5b084d2`, with round 3's commands, and the question is whether anything
moved.

The release itself is the new part. For the first time, this round measures what CI
publishes rather than only local builds:

* the Linux program in the new package: its glibc floor and its hardening;
* the Windows program's hardening, which round 3 listed under *Not run* for lack of a
  Windows artifact (that check produced L-1);
* whether CI builds the same program twice from the same commit.

**Threat model:** unchanged from [`THREAT_MODEL.md`](THREAT_MODEL.md).

**Result: every measurement equals round 3's. Of the new ones, two fall short, both on Windows: L-1 and L-2.**

* **Memory residue:** the same counts as round 3, in every cell, under all four
  configurations.
* **Sanitizers:** nothing reported on the core suite or the desktop's race reproducer.
* **Header-parser proof:** still holds.
* **Reproducible build:** the release tree builds to one program three ways locally.
  Two independent CI runs built byte-identical Linux programs. Their Mac programs differ only
  inside the embedded signature. Their Windows programs differ in 20 bytes of link
  bookkeeping, which `DESIGN.md` did not allow for: L-2, corrected there now.
* **The Linux program:** needs glibc 2.35 at most, and has the same ELF hardening as a local
  build.
* **The Windows program:** has ASLR and DEP but not Control Flow Guard. That is
  [L-1](AUDIT_2026-12-14.md#l-1--the-windows-program-is-built-without-control-flow-guard-hardening-older-than-this-change),
  older than this release and not fixed in it.

---

## Claims verified

| Claim | How it was verified this round | Strength |
|---|---|---|
| Record secrets are wiped on drop | `memory_residue.rs`, record-field sentinel: normal allocator (dev and release), ASan, TSan | **observed**: 0 copies at every dropped stage under all four; the live control finds 2 under all four |
| No stage after the KDF retains the master password | same test | **observed**: every dropped stage equals the KDF stage's own count (normal 0, ASan 2, TSan 0), as in rounds 2 and 3 |
| `Header::parse` never panics on hostile bytes | Kani 0.68.0, `header_parse_never_panics_on_short_hostile_input` | **proved** for every input of 0–32 bytes: `VERIFICATION:- SUCCESSFUL`, **0 of 403** checks failed (10 unreachable), 4.4 s. Round 3's count |
| The `doc_*` path helpers keep their invariants | not run with Kani (*Not run*) | **sampled**: the `doc_paths` fuzz target, 1,122,025 executions, 0 crash artifacts |
| The parsers never panic on hostile input | 6 fuzz targets, 120 s each; `merge_from` again for 600 s | **sampled**: 121,945,574 + 67,725 executions, 0 crash artifacts |
| No data races | ThreadSanitizer, core suite, `-Zbuild-std`; the desktop's `#[ignore]`d accept-loop reproducer | **observed**: 412 tests, 0 reports (152 s); the reproducer, 0 reports. Not re-run under gdb: `single_instance.rs` is unchanged since round 3 showed it reaches its target |
| No memory errors or leaks | ASan + LSan, core suite, `-Zbuild-std` | **observed**: 412 tests, 0 reports (89 s) |
| The core contains no `unsafe` | `cargo geiger`, from `crates/vaultis-core` | **observed**: `vaultis-core 0.8.0` 0/0 in every category, `#![forbid(unsafe_code)]`. geiger exits 1 on round 3's same 10 "never scanned" warnings |
| No unused dependencies | `cargo machete` | **observed**: none |
| The build is reproducible from source | `5b084d2`: release build in `target/`; in a fresh target directory; from its `git archive` at a different path | **observed**: one SHA-256 three times, given the same `CARGO_HOME` path (round 3) |
| CI builds the same program twice | two dry runs of `5b084d2`, 49228214042 and 49228224107, dispatched seconds apart | **observed**: the Linux `vaultis-gui` is byte-identical, `471ccb4a…`. The Mac `vaultis-gui` differs in 62 bytes, 31 per slice, all inside the embedded code signatures (Mach-O `LC_CODE_SIGNATURE`), which seal the bundle's resources. The Windows `vaultis-gui.exe` differs in 20 bytes, all link bookkeeping: four time stamps and the debug-symbols file's identifier (L-2). The packages differ, by design: each seeds a freshly encrypted practice vault |
| The release contains only the app | the local builds; the three dry-run packages | **observed**: `release/` holds `vaultis-gui` alone; no package carries the removed `vaultis` / `vaultis.exe` |
| The Linux package runs on glibc 2.35 | the CI job runs the program inside `ubuntu:22.04`; `objdump -T` | **observed**: it ran there, and its highest symbol version is `GLIBC_2.35`. It links `libgcc_s`, `libm`, `libc` and the loader only |
| The shipped programs are hardened | `readelf` (Linux), `pefile` 2024.8.26 (Windows), `file` (macOS) | **observed**: Linux PIE, full RELRO, non-executable stack, stripped. Windows GUI subsystem, ASLR (high entropy) and DEP, **no CFG** (L-1). macOS universal, x86_64 + arm64, PIE |

---

## The memory-residue measurements

Hits are *master-password / record-field*, counted across the child's anonymous memory.

| stage | normal (dev) | normal (release) | ASan | TSan |
|---|---:|---:|---:|---:|
| `none` (control: must be 0) | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| `hold` (control: must be > 0) | 1 / 2 | 1 / 2 | 3 / 2 | 1 / 2 |
| `kdf` | 0 / 0 | 0 / 0 | 2 / 0 | 0 / 0 |
| `create` | 0 / 0 | 0 / 0 | 2 / 0 | 0 / 0 |
| `record` | 0 / 0 | 0 / 0 | 2 / 0 | 0 / 0 |
| `drop` | 0 / 0 | 0 / 0 | 2 / 0 | 0 / 0 |

Every cell equals round 3's. ASan's 2 copies from the KDF stage on are the accepted residual
D-1. The scan covered 1.6–1.7 MB of anonymous memory under the normal allocator, 334–336 MB
under ASan and 201–203 MB under TSan. Default `ASAN_OPTIONS`/`TSAN_OPTIONS`, as in rounds 2
and 3.

---

## Reproducible build

| build | SHA-256 of `vaultis-gui` |
|---|---|
| `5b084d2`, release, `target/` | `d001bf35262efa676214a40449e11d2ecba59272348c8adee881181ea7605df6` |
| `5b084d2`, release, fresh target directory, same path | `d001bf35262efa676214a40449e11d2ecba59272348c8adee881181ea7605df6` |
| `git archive` of `5b084d2`, at a different path, its own target directory | `d001bf35262efa676214a40449e11d2ecba59272348c8adee881181ea7605df6` |
| CI, dry run 49228214042, Linux package | `471ccb4abff573e6fdcb402006e0f54b46089006f01f74006ca36e0c34fbb04b` |
| CI, dry run 49228224107, Linux package | `471ccb4abff573e6fdcb402006e0f54b46089006f01f74006ca36e0c34fbb04b` |
| CI, the v0.8.0 tag build 49230543344, of `4d487cb`, Linux package | `471ccb4abff573e6fdcb402006e0f54b46089006f01f74006ca36e0c34fbb04b` |

The local and CI hashes differ, and should. The local build links against this machine's
glibc, and the binary records the dependency registry's absolute path. That is 765 strings
naming `~/.cargo/registry/src/…` here, and 765 naming `/github/home/.cargo/registry/src/…`
in the CI build. Round 3 counted 882 on `a4e1e29`. The CI build names no path of this
machine and nothing under `/home/runner` or `/Users`. So the condition round 3 added to
`DESIGN.md` §9.15 still holds: a rebuild matches when it is made from a `CARGO_HOME` at the
same path.

**Binary hardening.**

* **Local** `target/release/vaultis-gui`: PIE (`Type: DYN`, `FLAGS_1: NOW PIE`), full RELRO
  (`GNU_RELRO` + `BIND_NOW`), `GNU_STACK RW`.
* **CI Linux program:** the same, and stripped (no `.symtab`).
* **Windows `vaultis-gui.exe`** (dry run 49217211969):
  * Subsystem 2, Windows GUI, so no console window.
  * `DllCharacteristics 0x8160`: `HIGH_ENTROPY_VA`, `DYNAMIC_BASE`, `NX_COMPAT`,
    `TERMINAL_SERVER_AWARE`.
  * No `GUARD_CF`, and load-config `GuardFlags 0x100` with no function table, so CFG is off
    (L-1).
  * 18 imports, every one a Windows system DLL: `advapi32`, `api-ms-win-core-synch-l1-2-0`,
    `bcryptprimitives`, `combase`, `dwmapi`, `gdi32`, `imm32`, `kernel32`, `ntdll`, `ole32`,
    `oleaut32`, `opengl32`, `setupapi`, `shell32`, `shlwapi`, `uiautomationcore`, `user32`,
    `uxtheme`.
  * No C runtime DLL, as `+crt-static` intends.
* **macOS `vaultis-gui`:** a universal binary, with `PIE` on the x86_64 slice.

---

## Accepted residuals and stale claims

* `HARDENING.md` holds no claim about the PE protections, so L-1 contradicts nothing written.
  It is the first measurement of them.
* `DESIGN.md` §9.15 said the build is reproducible, without naming a platform. Measured
  across two CI runs, that holds for the Linux program. The Mac program differs only in its
  signature, and the Windows program in 20 bytes of link bookkeeping (L-2). §9.15 now says
  so.
* D-1, the master-password copies ASan keeps from the KDF stage on, is unchanged at 2.

---

## Not run

* **The three `doc_*` Kani harnesses.** They did not terminate within 20 minutes in round 1.
  Their code has not changed since round 3. The `doc_paths` fuzz target samples the same
  properties.
* **The desktop crate under the sanitizers as a whole.** Only its race reproducer ran under
  TSan, as in every round.
* **The race reproducer under gdb.** `single_instance.rs` is unchanged since round 3, which
  showed it reaches its target: 200 connections accepted.
* **CFG on Windows, and any Windows run.** No Windows machine is available here (L-1).
* **The power-loss run** (`tests/dmflakey_powerloss.sh`) needs root.

---

## Reproduction appendix

```bash
# memory residue, normal allocator, dev and release
cargo test -p vaultis-core --test memory_residue -- --nocapture
cargo test -p vaultis-core --release --test memory_residue -- --nocapture

# sanitizers: separate target directories, never shared
CARGO_TARGET_DIR=.audit/t-address RUSTFLAGS=-Zsanitizer=address RUSTDOCFLAGS=-Zsanitizer=address \
  cargo +nightly test -p vaultis-core -Zbuild-std --target x86_64-unknown-linux-gnu
CARGO_TARGET_DIR=.audit/t-thread RUSTFLAGS=-Zsanitizer=thread RUSTDOCFLAGS=-Zsanitizer=thread \
  cargo +nightly test -p vaultis-core -Zbuild-std --target x86_64-unknown-linux-gnu
# (each then again with `--test memory_residue -- --nocapture`)
CARGO_TARGET_DIR=.audit/t-thread-desktop RUSTFLAGS=-Zsanitizer=thread RUSTDOCFLAGS=-Zsanitizer=thread \
  cargo +nightly test -p vaultis -Zbuild-std --target x86_64-unknown-linux-gnu --lib \
  single_instance::tests::focus_accept_thread_is_race_free -- --ignored --nocapture

# bounded proof
cd crates/vaultis-core && env -u CARGO -u RUSTUP_TOOLCHAIN \
  cargo kani --harness header_parse_never_panics_on_short_hostile_input > kani.log 2>&1

# reproducible build: three local builds, one hash
cargo build --release -p vaultis --bins
CARGO_TARGET_DIR=.audit/t-repro-r4 cargo build --release -p vaultis --bins
git archive HEAD | tar -x -C /elsewhere/src && (cd /elsewhere/src && \
  CARGO_TARGET_DIR=/elsewhere/target cargo build --release -p vaultis --bins)
strings -n 8 target/release/vaultis-gui | grep -c "$HOME/.cargo/registry"

# the CI builds: two dry runs of one commit, then compare the programs inside
gh workflow run release.yml --ref main; gh workflow run release.yml --ref main
gh run download RUN_ID -n vaultis-linux-x86_64 -D run1      # and RUN_ID_2 into run2
tar -xzf run1/*.tar.gz -C x1 && tar -xzf run2/*.tar.gz -C x2
sha256sum x1/vaultis/vaultis-gui x2/vaultis/vaultis-gui
objdump -T x1/vaultis/vaultis-gui | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1

# hardening, dependency trust
readelf -hlWd target/release/vaultis-gui
python3 -c 'import pefile, sys; pe = pefile.PE(sys.argv[1]); print(hex(pe.OPTIONAL_HEADER.DllCharacteristics))' vaultis-gui.exe
cargo machete && (cd crates/vaultis-core && cargo geiger)
```

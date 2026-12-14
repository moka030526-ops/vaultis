# Deep Audit — 2026-12-13, round 3

The [`deep-audit`](../.claude/skills/deep-audit/SKILL.md) pass on the same change as
[`AUDIT_2026-12-13_round3.md`](AUDIT_2026-12-13_round3.md): compaction moved into the app
(`2a8b73a`), then the command-line program removed (`a4e1e29`), on top of `cb94bfb`. The
question here is whether the **standing claims still hold** after it.

Two parts of the change bear on those claims. The command line's removal changes the binary
set, so this round runs the reproducible-build and binary-hardening checks that round 2
deferred to it. And the core lost code: `vault/tree.rs`, with its own bounded readers, and
the free-standing `backup()`. It also changed `serialize_secret_json`, the function whose
exact sizing keeps plaintext JSON from being stranded in freed buffers. The residue
measurement is the instrument for that last one.

**Threat model:** unchanged from [`THREAT_MODEL.md`](THREAT_MODEL.md). An attacker already
running as the user with the vault unlocked is out of scope, so the memory measurements below
concern *secret lifetime*, not a new way in.

**Result: no finding, and every claim checked holds at round 2's strength or better.**

* **Memory residue.** The numbers equal round 2's under all three allocators. Under each, the
  record-field sentinel is gone after every drop and the live control still finds it.
* **Sanitizers.** They report nothing on the core suite.
* **Header-parser proof.** It still succeeds.
* **Reproducible build.** This check was deferred from round 2 and now passes all three ways:
  a rebuild at the same path, a fresh target directory, and a `git archive` copy built at a
  different path. One condition the claim never stated is now measured: the binary records
  the dependency registry's absolute path 882 times. So a rebuild matches only when it is
  made from a `CARGO_HOME` at the same path. `DESIGN.md` now says so.
* **Race reproducer.** One instrument check is new. The reproducer's plain run finished in
  under 5 ms, too short to show it reached the code it targets. Re-run under gdb with TSan
  still on, it made 201 `accept4` calls for 200 connections and reported no race.

---

## Claims verified

| Claim | How it was verified this round | Strength |
|---|---|---|
| Record secrets are wiped on drop | `memory_residue.rs`, record-field sentinel, under a normal allocator (dev and release builds), ASan and TSan | **observed**: 0 copies at every dropped stage under all of them; the live control finds 2 under all of them |
| No stage after the KDF retains the master password | same test | **observed**: every dropped stage equals the KDF stage's own count (normal 0, ASan 2, TSan 0), as in round 2 |
| `Header::parse` never panics on hostile bytes | Kani 0.68.0 / CBMC 6.11.0, `header_parse_never_panics_on_short_hostile_input` | **proved** for every input of 0–32 bytes: `VERIFICATION:- SUCCESSFUL`, **0 of 403** checks failed (10 unreachable), 27.2 s on a loaded machine. The count is round 2's under the same dev profile. The parser and the harness are unchanged |
| The `doc_*` path helpers keep their invariants | not run with Kani (see *Not run*) | **sampled**: the `doc_paths` fuzz target, 459,446 executions, 0 crash artifacts. The helpers changed only in visibility this round |
| The parsers never panic on hostile input | 6 fuzz targets, 120 s each; `merge_from` again for 600 s | **sampled**: 70,760,852 + 16,222 executions, 0 crash artifacts |
| No data races | ThreadSanitizer, core suite, `-Zbuild-std`; the desktop's `#[ignore]`d accept-loop reproducer, also under gdb | **observed**: 398 unit + 14 integration tests, 0 race reports (522 s, beside a mutation run); the reproducer, 0 reports, and under gdb 200 connections accepted (below) |
| No memory errors or leaks | ASan + LSan, core suite, `-Zbuild-std` | **observed**: 398 unit + 14 integration tests, 0 reports (332 s) |
| The crate contains no `unsafe` | `cargo geiger`, from `crates/vaultis-core` | **observed**: `vaultis-core 0/0` in every category, `#![forbid(unsafe_code)]`. geiger exits 1 on the same 10 "never scanned" warnings as round 2: six dependencies' `README.md` and four build-script `private.rs` files |
| No unused dependencies | `cargo machete` | **observed**: none. The lockfile lost 11 crates (`crossterm` and its tree) and gained none |
| The build is reproducible from source | `a4e1e29`: release build (`target/`); release build in a fresh target directory at the same path; release build of its `git archive` at a **different path** with a different target directory | **observed**: SHA-256 identical across all three. **Given the same `CARGO_HOME` path** (below) |
| The release contains only the app | the same builds; `cargo metadata` | **observed**: each `release/` directory holds `vaultis-gui` and no other program; `vaultis-testkit` has `required-features = ["fault-injection"]` |

The core suite is 20 tests smaller than round 2's 417 + 15. That is 25 deleted unit tests of
the removed code, 5 added, and the deleted tree round trip in `metamorphic.rs`. Round 2's
count was taken before one test moved into core, so the unit count at `cb94bfb` was 418:
418 − 25 + 5 = 398.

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

Every cell equals round 2's. ASan's 2 copies at the KDF stage are the accepted residual D-1,
at the count `HARDENING.md` records for this build profile. This round changed
`serialize_secret_json`, so the `record` and `drop` rows are the ones that matter. The plaintext
JSON a save produces would show up there as record-field hits, and there are none under any
allocator. Default `ASAN_OPTIONS`/`TSAN_OPTIONS`, as in round 2.

---

## The race reproducer reaches its target

`focus_accept_thread_is_race_free` has four threads open 200 connections to the real focus
socket while the main thread pokes the same `egui::Context`. The accept thread handles each
connection by calling into that `Context`. The test asserts nothing itself; TSan is the
assertion. Its plain run under TSan finished in "0.00 s", which is too fast to show that the
accept thread handled anything before the process exited. If it had not, "0 reports" would
mean nothing.

So the same TSan binary was run under gdb, with counting breakpoints on `accept4` and
`connect`. Each call hits two locations, TSan's interceptor and libc. The counts were 402
`accept4` hits, which is 201 calls: 200 that returned a connection, plus the last one, still
blocked when the process exited. There were 400 `connect` hits, which is 200 calls, all
succeeding on the first try. TSan, running under gdb, reported nothing. The cross-thread
sharing is exercised, and race-free in the interleavings observed. `single_instance.rs` is
unchanged this round.

---

## Reproducible build

| build | path | SHA-256 of `vaultis-gui` |
|---|---|---|
| release, `target/` | `/home/…/vaultis` | `56d385ffad64cda5ddcf4fe83c3e4dcd881c78bbd04f16a7b12cc5ea792d53eb` |
| release, fresh target directory | `/home/…/vaultis`, `.audit/t-repro-a` | `56d385ffad64cda5ddcf4fe83c3e4dcd881c78bbd04f16a7b12cc5ea792d53eb` |
| `git archive` of `a4e1e29` | `~/.cache/vaultis-repro3/src`, its own target directory | `56d385ffad64cda5ddcf4fe83c3e4dcd881c78bbd04f16a7b12cc5ea792d53eb` |

Local hashes from Rust 1.100.1, not the hashes of what CI publishes.

**The `CARGO_HOME` condition.** Neither the source path nor the target path appears in the
binary. The dependency registry path does: `strings` finds 882 occurrences of
`~/.cargo/registry/src/…`, as expanded on this machine. They are the source locations rustc
records for code compiled from each dependency, such as panic locations. A rebuild from a
`CARGO_HOME` at any other path changes those bytes. So "reproducible from source" holds for
the same commit and toolchain, built from a `CARGO_HOME` at the same path, and
`DESIGN.md` §9.15 now says so. A release built on a person's own machine also carries their
home-directory path, and with it their user name. The shipped Windows and macOS builds come
from CI runners, so theirs carry the runner's. Remapping the prefix (rustc's
`--remap-path-prefix`, or Cargo's `trim-paths` where the toolchain supports it) would remove
the condition. That is a build change, left for a decision rather than made here.

**Binary hardening** (`target/release/vaultis-gui` of `a4e1e29`): **PIE** (`Type: DYN`,
`FLAGS_1: NOW PIE`), **full RELRO** (`GNU_RELRO` + `BIND_NOW`), **non-executable stack**
(`GNU_STACK RW`), stripped (no `.symtab`). Stack canaries are absent, which is Rust's default:
inconclusive rather than a finding.

---

## Not run

* **The three `doc_*` Kani harnesses.** They did not terminate within 20 minutes in round 1
  and were not run in round 2. Their code changed only in visibility this round, so a run
  would repeat round 1's non-result. The `doc_paths` fuzz target samples the same properties.
* **The desktop crate under the sanitizers as a whole.** Only its race reproducer ran under
  TSan, as in every round. The rest of its suite (GUI state, the launch path) is not
  instrumented.
* **The PE side of binary hardening** (`/DYNAMICBASE`, `/NXCOMPAT`, `/GUARD:CF`). No Windows
  artifact was built locally. CI's Windows job builds the shipped one.
* **The power-loss run** (`tests/dmflakey_powerloss.sh`). It needs root and a device-mapper
  target. Its verdict, `crashop verify`, now has a test (T-4 in [`AUDIT_2026-12-13_round3.md`](AUDIT_2026-12-13_round3.md)).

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

# the reproducer under gdb, counting the accept thread's calls (binary path from the run above)
gdb -q -batch -x count-accept.gdb --args <test binary> \
  --exact single_instance::tests::focus_accept_thread_is_race_free --ignored
#   count-accept.gdb: counting breakpoints on accept4 and connect (`commands … continue`),
#   `run`, then `info breakpoints` for the hit counts

# bounded proof
cd crates/vaultis-core && env -u CARGO -u RUSTUP_TOOLCHAIN \
  cargo kani --harness header_parse_never_panics_on_short_hostile_input > kani.log 2>&1

# reproducible build: three builds, one hash
cargo build --release -p vaultis --bins
CARGO_TARGET_DIR=.audit/t-repro-a cargo build --release -p vaultis --bins
git archive HEAD | tar -x -C /elsewhere/src && (cd /elsewhere/src && \
  CARGO_TARGET_DIR=/elsewhere/target cargo build --release -p vaultis --bins)
sha256sum target/release/vaultis-gui .audit/t-repro-a/release/vaultis-gui /elsewhere/target/release/vaultis-gui
strings -n 8 target/release/vaultis-gui | grep -c "$HOME/.cargo/registry"

# hardening, dependency trust
readelf -hlWd target/release/vaultis-gui
cargo machete && (cd crates/vaultis-core && cargo geiger)
```

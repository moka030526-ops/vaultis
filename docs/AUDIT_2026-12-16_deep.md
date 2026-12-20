# Deep Audit — 2026-12-16: earlier usernames and passwords

The [`deep-audit`](../.claude/skills/deep-audit/SKILL.md) pass for
[`AUDIT_2026-12-16.md`](AUDIT_2026-12-16.md). A password can now be in memory several times:
the latest, the earlier values, and the history entries. So the memory test was extended,
and the standing claims were measured again.

**Which tree.** The core measurements ran on the final core program code; only one core test
changed after them. The Linux program was measured again on the final tree. The desktop race
check ran before the last small changes to the desktop forms, none of which touch its code.

**Threat model:** unchanged from [`THREAT_MODEL.md`](THREAT_MODEL.md).

**Result: the standing claims hold, after one fix.** The extended memory test found L-1, a
copy of a changed password, in this tree and in the published 0.8.1. It is fixed. A new
residual, D-2, is accepted and recorded.

---

## Claims verified

| Claim | How it was verified this round | Strength |
|---|---|---|
| Record secrets are wiped on drop | `memory_residue.rs`, now with a password that is changed, so that it moves to the earlier values and the history: normal allocator (dev and release), ASan, TSan | **observed**: 0 copies at every dropped stage under all four; the live control finds 3. Without L-1's fix, ASan finds 1 |
| No stage after the KDF retains the master password | same test | **observed**: every dropped stage equals the KDF stage's count (normal 0, ASan 2, TSan 0), as before |
| `Header::parse` never panics on hostile bytes | Kani, `header_parse_never_panics_on_short_hostile_input` | **proved** for every input of 0–32 bytes: `VERIFICATION:- SUCCESSFUL`, **0 of 403** checks failed (10 unreachable) |
| The parsers never panic on hostile input | 6 fuzz targets, 120 s each; `merge_from` again for 600 s | **sampled**: 269,820,674 + 104,390 executions, 0 crash artifacts |
| Hostile version data never panics | a throwaway test: date, trim, save, export | **sampled**: 200,000 vaults |
| No memory errors or leaks | ASan + LSan, core suite, `-Zbuild-std` | **observed**: 424 tests, 0 reports |
| No data races | TSan: the core suite, and the desktop's accept-loop reproducer | **observed**: 424 tests and the reproducer, 0 reports |
| The core contains no `unsafe` | `cargo geiger`, from `crates/vaultis-core` | **observed**: 0/0 in every category; geiger exits 1, as in earlier rounds |
| No unused dependencies | `cargo machete` | **observed**: none |
| The Linux build is reproducible from source | three builds of the final tree: in `target/`, in a fresh target directory, and from a copy at another path | **observed**: `9ae08292…` three times |
| The Linux program is hardened | `readelf`, `file`, `strings` on that build | **observed**: PIE, full RELRO, non-executable stack, stripped; 765 registry paths, none of this tree |

---

## The memory-residue measurements

Hits are *master-password / record-field*, across the child's anonymous memory, with L-1
fixed. The record field is now changed before the photograph.

| stage | normal (dev) | normal (release) | ASan | TSan |
|---|---:|---:|---:|---:|
| `none` (control: must be 0) | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| `hold` (control: must be > 0) | 1 / 3 | 1 / 3 | 3 / 3 | 1 / 3 |
| `kdf` | 0 / 0 | 0 / 0 | 2 / 0 | 0 / 0 |
| `create` | 0 / 0 | 0 / 0 | 2 / 0 | 0 / 0 |
| `record` | 0 / 0 | 0 / 0 | 2 / 0 | 0 / 0 |
| `drop` | 0 / 0 | 0 / 0 | 2 / 0 | 0 / 0 |

The live control was 2 in earlier rounds. ASan's 2 master-password copies are the accepted
residual D-1.

**A trap for the next round.** The ASan build directory was shared with a copy of the tree,
and cargo took the copy's build for this one's: the fixed tree appeared to fail. The result
counts only after `cargo clean -p vaultis-core` in that directory.

---

## D-2 — opening a vault leaves history entries in the JSON parser's buffer

New, Low, accepted, and recorded in `HARDENING.md`. `serde_json` unescapes a string that
contains an escape in a buffer of its own, and frees it unwiped. Every history entry of a
change contains quotes, so opening a vault leaves passwords that were ever changed in freed
memory.

**Measured** with a throwaway stage that reopens the vault: ASan finds 2 copies, and 0 when
the history has no password change. The normal allocator gives 0 both ways, dev and release.

It predates this change. An earlier value held in the new fields takes the same path only if
it contains a character that JSON escapes, such as a quote or a backslash.

---

## Not run

* **The three `doc_*` Kani harnesses.** They have not finished in any round, and this change
  does not touch that code. The `doc_paths` fuzz target samples the same properties:
  8,569,429 executions this round.
* **The desktop crate under the sanitizers as a whole.** Only its race reproducer ran.
* **The Windows and Mac programs, and the glibc floor of the Linux package.** CI builds
  those, and nothing has been pushed.
* **The power-loss run** (`tests/dmflakey_powerloss.sh`) needs root.

---

## Reproduction appendix

```bash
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
cargo +nightly fuzz run merge_from -- -max_total_time=600 -print_final_stats=1
cargo machete && (cd crates/vaultis-core && cargo geiger)
```

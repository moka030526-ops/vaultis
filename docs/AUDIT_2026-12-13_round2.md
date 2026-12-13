# Audit — 2026-12-13, round 2

A change-scoped static + dynamic audit of three commits on top of `b1a8bf8`, and of a fourth
that this round's mutation run asked for:

* `6111f25` **Shared helpers and dead code.** Code that existed in two or three copies now
  exists once: the bounded no-follow file read (`fsutil::read_bounded_nofollow`, behind the
  storage, vault-tree and desktop-prefs readers), temp-file suffixes, 0700 directory
  hardening, directory fsync, the `YYYY-MM-DD HH:MM:SS UTC` format (`records::format_time`,
  for the desktop and the FFI), the export file-naming rule (the CLI's own copy replaced by
  `vault::unique_export_path`), and how sync and update-from add record types to the category
  lists (`TypeLists::learn_*`). The crash harness's per-operation arms that differed only in
  the call they made are merged. Removed: the throwaway `migrate-doc-paths` command and its
  core module, which the user retired (every vault in use already has owner-first paths),
  plus `records::trim_all_accounts` (no caller) and `records::is_compact_utc` (used only by
  the migration).
* `afef0d6` **Test speed.** The dev profile builds the workspace at opt-level 1 and
  dependencies at 2. cargo-nextest runs each test in its own process. CI runs clippy and each
  test configuration as separate parallel jobs, and `scripts/test.sh` runs the same
  configurations locally, side by side.
* `6d76aca` **Comment cleanup.** It removes comments that explained Rust syntax or restated
  the next line, and changes no code.
* `ec033ff` **Test placement.** The test for `format_time` moved to `vaultis-core`, where the
  function now lives (finding T-1).

Together: 59 files, +581 / −2,098 lines; Rust alone +389 / −2,057.

**The claim under audit** is the one the change was asked to keep: **100% functional
equivalence, and no security regression.** Apart from the retired migration, the product must
behave exactly as before.

**Threat model:** unchanged from [`THREAT_MODEL.md`](THREAT_MODEL.md). No input surface was
added. Two surfaces were moved: the bounded readers, which take attacker-writable files
(`prefs.json`, `last_root.txt`, the volume, the manifest, an import mirror), and the file
names an export writes. A move is where a guard goes missing, so those two got the closest
reading.

**What this round went after:**

1. Is each shared helper exactly what every copy it replaced did? That means the open flags
   (`O_NOFOLLOW`), the size cap and its off-by-one, error mapping, permission bits, suffix
   length and output format.
2. Did a deletion remove something that is still reachable?
3. Did the comment cleanup touch a single code token?
4. Does the faster test profile weaken a check? Debug assertions, overflow checks and the
   release build are the ones at stake.
5. Does running each test in its own process hide a bug that only shows when tests share one?
6. Does the new CI layout add supply-chain or permission risk, through its new action and its
   per-job caches?

**Result: no defect, and the equivalence claim holds.** Every shared helper matches each copy
it replaced, line for line on the security-relevant parts, and the matrix passes with only the
retired migration's tests gone. With comments stripped, the cleanup leaves every file's code
tokens identical. The faster profile keeps both run-time checks on. Mutation testing found one
real gap, T-1: a test left behind in another crate when its function moved. It is fixed. The
other survivors are unobservable, are outside the run's feature set, or belong to the console
binary, which the next change removes (the user asked for that during this round).

---

## Findings

### T-1 — `format_time`'s test stayed in the desktop crate when the function moved to core (test coverage; no product defect)

**What happened.** `6111f25` moved `format_time` from the desktop's `gui/widgets.rs` into
`vaultis-core` (`records/dates.rs`). Its only direct test, `formats_timestamps`, stayed in
`gui_tests.rs`. cargo-mutants runs the tests of the crate that contains a mutant, so for core
the function had no test at all. Three mutants survived: the body replaced by `String::new()`,
the body replaced by `"xyzzy"`, and `ts <= 0` flipped to `ts > 0`. The last one would print
"never" for every real time and nothing for an unset one.

**Why it is not a product defect.** The function is correct and the desktop test passes. The
gap is that core no longer guards its own code, so a later change made from inside core could
break both front-ends without failing core's tests.

**Fix.** `ec033ff` moves the test to `records_tests.rs` (as
`format_time_is_utc_with_never_for_an_unset_stamp`, next to the other date tests) and adds the
1-second boundary. All three mutants are now caught (see *Verification*).

---

## Surviving mutants, classified

The run covered the code-only diff of the first three commits. Comment-only hunks were
dropped, because a comment yields no mutant and only slows `--in-diff` matching. That left 58
mutants: **42 caught, 15 missed, 1 unviable, 0 timeouts**.

| Survivors | Class | Disposition |
|---|---|---|
| `format_time`: body → `String::new()`, body → `"xyzzy"`, `<=` → `>` | test-placement gap | **T-1**, fixed in `ec033ff`; all three caught on re-run |
| `crashop` (×3): body → `Ok(())`, two `==` → `!=` | the function exists only with `fault-injection`, and the run used default features | not a gap: re-run with `--features vaultis/fault-injection`, **all three caught** |
| `rand_suffix` → `Ok(String::new())` and → `Ok("xyzzy")`; `sync_dir` → `()`; `sync_parent_dir` → `()`; `delete !` in `sync_parent_dir`'s "use `.` for a bare file name" guard | unobservable | the same mutants of the former copies are recorded as unobservable in [`HARDENING.md`](HARDENING.md): an fsync leaves no trace a test can see, the suffix's uniqueness cannot be tested deterministically, and the guard only matters for a bare file name with no directory. Accepted, as before |
| `CompactFlags::is_only_dry_run` → `true`, its `&&` → `\|\|`; `main`'s update-from guard `&&` → `\|\|`; `cli_extract` → `Ok(())` | pre-existing gaps in the console binary's tests: no test passes `update-from` a compact flag other than `--dry-run`, and none runs `extract` end to end | these lines were not changed, only neighbours of changed lines. The console binary is deleted by the next change |
| unviable: `>` → `<` in `read_bounded_nofollow`'s size check | tool artifact: `buf.len() as u64 < max` parses as generic arguments on `u64`, so the mutant does not compile | the other two mutants of that comparison, `>=` and `==`, are both caught, so the cap's boundary is tested |

---

## Leads chased and refuted

* **A shared reader dropping `O_NOFOLLOW`, or changing the cap's off-by-one.** The three old
  readers and the new one open with the same flags (`O_NOFOLLOW` on unix, a plain open
  elsewhere). Each reads `take(max + 1)` and refuses at `len > max`. The error mapping is kept
  at each call site: storage → `StorageError::TooLarge`, vault tree → `VaultError::TooLarge`,
  prefs → `InvalidData` "file exceeds the size cap". Mutation confirms the boundary: `>=` and
  `==` are caught.
* **Temp names getting shorter or more predictable.** Both old `rand_suffix` copies took 8
  bytes from the OS RNG as 16 hex characters, and the shared one does the same. The
  `.vault.pmv.*.tmp` sweep pattern is unchanged.
* **Directory permissions.** Both `harden_dir` copies set 0700, best-effort, and so does the
  shared one. `harden_dir` → `()` is caught.
* **Export file names.** The CLI's `unique_path` and core's `unique_export_path` had the same
  body; the only CLI call site now passes the same two arguments to the core function, and
  the desktop GUI already used it. The CLI's name-collision tests now call the core function
  and pass.
* **The timestamp format.** The desktop and FFI copies were byte-identical; both now call
  `format_time`. The FFI test pins the format to the desktop's.
* **The category learning.** `learn_asset_type` and `learn_account_type` apply
  `display_safe` and trim, skip empties, count additions, and add a subtype only under a
  non-empty type, exactly as both old loops did. The sync and merge tests that count additions
  pass unchanged.
* **Removing the migration removed something still in use.** No: `cargo public-api` shows
  core losing exactly `is_compact_utc`, `trim_all_accounts`, the `vault::migrate` module and
  `OpenVault`'s two migration methods, and a search finds no reference to any of them outside
  the changelog and earlier audit docs. `staged_rewrite` lost no parameter, and the password
  change and compaction still go through it.
* **The comment cleanup changing code.** A Rust-aware lexer stripped comments from the 93
  touched files before and after, and every token stream is identical. The checker reports a
  difference when a single code token is changed on purpose, so the identical result is real.
* **The faster profile disabling a check.** cargo still passes `-C debug-assertions=on`, and a
  deliberate `u8` overflow still panics at opt-level 1. The release profile is untouched.
* **Per-process tests hiding shared-process bugs.** The same suite also ran with plain
  `cargo test`, which runs tests as threads in one process: **659 passed**. CI's macOS job
  stays on plain `cargo test` for this reason.
* **The new CI action.** `taiki-e/install-action@v2` is pinned by tag, the same way as the
  existing `dtolnay` and `Swatinem` actions. The repository's default workflow token is
  read-only (`default_workflow_permissions: read`). Each job's cache has its own key, so one
  configuration's artifacts cannot be restored into another's build.
* **`scripts/test.sh` as an injection point.** It runs fixed commands. Its arguments only
  choose from a fixed table of configurations, so no argument text reaches a shell.

---

## Verification

| Check | Result |
|---|---|
| `cargo clippy --workspace --all-targets --all-features -D warnings` | clean |
| The matrix, `scripts/test.sh` (nextest, each configuration in its own target directory), tree of `6d76aca` | default **659**; fault-injection **666**; release **659**; mobile feature set **428** core + **37** FFI; **0 failed**. The 1 skipped per desktop configuration is the `#[ignore]`d TSan reproducer, as before |
| The same, on `ec033ff` | default **659**; fault-injection **666**; release **659**; mobile feature set **429** core (T-1's test now counted in core) + **37** FFI; clippy clean; **0 failed** |
| Plain `cargo test --workspace --all-targets` (tests sharing a process) | **659 passed, 0 failed**, 1 ignored |
| Lock pair: `single_writer` (feature on) / `no_op_lock` (feature off) | 1 + 1 passed |
| Test lists vs `b1a8bf8` | differ only by the expected: the 9 `vault::migrate` tests, the 2 migration CLI tests, `is_compact_utc`'s test, one rename (`trim_all_trims_accounts_in_bulk_and_records_history`), and T-1's move |
| `cargo public-api` vs `b1a8bf8` | `vaultis-core`: **+** `records::format_time`, `vault::read_bounded_nofollow`, `vault::unique_export_path`; **−** the migration items above, `trim_all_accounts`, `is_compact_utc`. `vaultis-ffi`: identical |
| `cargo audit` / `cargo deny check` | **0 vulnerabilities** (519 crates); `advisories ok, bans ok, licenses ok, sources ok`. Same 4 unmaintained notices as round 1. `cargo deny` also warns `advisory-not-detected` for its RUSTSEC-2026-0192 (`ttf-parser`) ignore entry, as before |
| `cargo machete` | no unused dependency |
| `cargo mutants --in-diff` (code-only diff, 58 mutants, `--timeout 300`) | **complete**: 42 caught, 15 missed, 1 unviable, 0 timeouts; classified above |
| Re-run, `format_time` after `ec033ff` | **3 of 3 caught**, by the moved test |
| Re-run, `crashop` with `--features vaultis/fault-injection` | **3 of 3 caught** (by `tests/crash_recovery.rs`, which only builds with that feature) |
| Fuzzing: 6 targets, 120 s each, one after another | **73,795,682 executions, 0 crash artifacts**: `parse_header` 43,968,122; `parse_frame` 24,215,274; `parse_manifest` 3,763,633; `doc_paths` 1,727,834; `scan_volume` 113,723; `merge_from` 7,096 |

The sanitizer, memory-residue, Kani and dependency-trust checks are in
[`AUDIT_2026-12-13_round2_deep.md`](AUDIT_2026-12-13_round2_deep.md).

---

## Not run, or partial

* **`cargo fmt --check`.** Not run: the project is hand-formatted and CI has no `fmt` gate,
  the same as every round.
* **No Windows or macOS host.** CI's Windows and macOS jobs cover both on push.
* **The new CI matrix runs for the first time on push.** Its YAML parses and every job name
  and step was read through, but `actionlint` is not installed here. The first real run is the
  check.

---

## Reproduction appendix

```bash
# static
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo audit && cargo deny check && cargo machete

# every CI test configuration, side by side; then the same suite as threads in one process
scripts/test.sh
cargo test --workspace --all-targets
cargo test -p vaultis-core single_writer
cargo test -p vaultis-core --no-default-features no_op_lock

# public API, against a worktree of the base commit
cargo public-api -p vaultis-core > new.txt   # and in `git worktree add … b1a8bf8`, then diff

# mutation testing on the code-only diff, copies kept off tmpfs
git diff b1a8bf8 6d76aca -- '*.rs' > round.diff   # then drop the comment-only hunks
TMPDIR=$HOME/.cache/mutants-tmp cargo mutants --in-diff round.diff --timeout 300
TMPDIR=$HOME/.cache/mutants-tmp cargo mutants --in-diff round.diff -f crates/vaultis-desktop/src/main.rs \
    --re crashop --features vaultis/fault-injection --timeout 600

# fuzzing, 120 s per target
(cd fuzz && cargo +nightly fuzz build && for t in parse_header parse_frame parse_manifest \
    scan_volume doc_paths merge_from; do
  cargo +nightly fuzz run "$t" -- -max_total_time=120 -print_final_stats=1; done)
```

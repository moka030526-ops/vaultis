# Audit — 2026-12-13, round 3

A change-scoped static + dynamic audit of two commits on top of `cb94bfb`, the end of round 2:

* `2a8b73a` **Compaction in the app.** Config → *Compact the vault*, in edit mode, removes the
  leftover document blocks and trims edit history (all of it, or everything before a date).
  *Preview* reports what would be freed; *Compact now…* arms a red confirmation row whose
  *Compact* button runs it. By default it first backs the encrypted vault up to the Backup
  destination, which must be outside the vault folder. It is refused while any form holds
  unsaved edits, and a failure drops the session back to the unlock screen. In the core, a
  history-only compaction whose save fails now poisons the handle to read-only, as a failed
  rekey commit already did.
* `a4e1e29` **The command-line program removed.** The console binary `vaultis` (`main.rs`) and
  its tests are gone, and so is the core code only it used: `vault/tree.rs` (the plaintext
  mirror's export and import, the whole-vault JSON dump, bulk document extraction), the
  free-standing `backup()`, `VaultError::NoSuchPartition` and `DecryptedDoc`. Four helpers
  became crate-private, and `partition_entries` became test-only. The crash and lock harness
  moved to a test-only binary, `vaultis-testkit`, which only a `fault-injection` build
  contains. `crossterm`, the `gui`/`clipboard` features and the static musl build went with
  it. Two additions compensate for the removal: the app now shows a non-default or rejected
  KDF cost in its status line (`KdfRequest`), because on Windows only the console program
  could show it; and `get_vaultis.bat` removes the retired `vaultis.exe` on upgrade, labelling
  `previous\` from a new `vaultis-version.txt` that the release now ships.

Together: 67 files, +1,962 / −4,517 lines; Rust alone 42 files, +1,449 / −3,796.

This round's own fixes follow as six commits, `b6e27e3` to `e9f604b`. Five add tests, and
one corrects a stale comment and a stale line in `HARDENING.md`.

**The claims under audit.**

1. The app's compaction keeps the command line's safety: it is refused without `--write`, its
   pre-backup can never land inside the vault, it is crash-safe, and a failure cannot leave
   the session out of step with the disk.
2. Removing the command line removes no guard that a remaining path still needs, and leaves
   no shipped code that only the command line used.
3. Upgrading an existing Windows install leaves no stale console program behind, and the
   installer's new deletion step cannot remove anything else.

**Threat model:** unchanged from [`THREAT_MODEL.md`](THREAT_MODEL.md). The input surface
shrinks: the plaintext-mirror import (an attacker-supplied tree of files) and the command
line's argument parsing are gone. Three things are new. The KDF note puts an environment
variable's value on screen, but that value is the user's own. The installer reads
`vaultis-version.txt` from the install folder, which has the same trust as the program file
beside it. And the installer now deletes files on upgrade.

**What this round went after:**

1. Does the app's compaction refuse in read-only mode, refuse a pre-backup inside the vault,
   and keep the session consistent with the disk when it fails?
2. Did deleting the command line delete a guard a remaining path still relies on? The
   candidates are the backup's lock and symlink checks, the blob-id and virtual-path allowlists
   for untrusted input, the Windows reserved-name repair, and the export-directory rule.
3. Is any production code left that only the command line called?
4. Can test-only code reach a release?
5. Can the installer's removal step delete anything other than the retired files? Does a
   downgrade leave a wrong label?
6. Does the release fail loudly if it cannot write the version file?
7. Did a deleted test take the only coverage of a behaviour the app still has?

**Result: no product defect. Every guard the command line shared with the app is still on
the app's path, though one lost its only test. Five test gaps were found, and all are fixed.**

Three gaps are in the new app code:

* The compaction panel works, but nothing tested its button wiring. With the *Preview*
  branch broken, *Preview* compacted for real without asking, and no test noticed (T-2).
* The panel's size formatting had no test (T-3).
* Nor did the code that reads the KDF variables (T-1).

Two gaps come from the deletion:

* The app's refusal to update a vault from itself had never been tested. Only the command
  line's copy had a test, and it went with the command line (T-5).
* The check that decides the manual power-loss run's verdict had never been tested at all.
  The mutation run reached it only because this round moved it (T-4).

Each gap now has a test that catches its mutants, and each test was checked against a
deliberately broken copy of the code. The round deletes 4,517 lines, adds 1,962, and drops
11 crates from the lockfile. In all six installer scenarios, the new removal step deleted
only its two named files.

---

## Findings

### T-1 — Nothing tested that the app reads the two KDF variables (test coverage; no product defect)

**What happened.** `a4e1e29` added `KdfRequest`, so that the app itself can report a
non-default or rejected KDF cost. Its four tests build requests by hand and check `resolve`.
None of them checks `from_env`, the function that reads `VAULTIS_KDF_MCOST_MIB` and
`VAULTIS_KDF_TCOST`. The mutant that replaces its body with `Default::default()` survived.
With that mutant, the app ignores both variables and creates every vault at the default cost,
yet the variables are the documented way to raise it ([`THREAT_MODEL.md`](THREAT_MODEL.md)).

**Why it was untested, and why it is not a product defect.** In edition 2024,
`std::env::set_var` is `unsafe`, and the crate forbids `unsafe`, so a test cannot set the
variables in its own process. The function itself is correct: the new test passes on it.

**Fix.** `kdf_request_reads_its_two_variables_from_the_environment` runs its own test binary
again as a child process, with both variables and a marker set, and the child checks what
`from_env` returns. The parent requires the child to succeed and to report `1 passed`, because
a name filter that matched nothing would also exit 0. `memory_residue.rs` uses the same
re-execution pattern. Negative control: with the mutant applied by hand, the test fails.
Commit `b6e27e3`.

### T-2 — No test clicked the compaction panel's *Preview* or its confirming *Compact* (test coverage; no product defect)

**What happened.** The panel's buttons set flags, and one `match` acts on them.
`Ok(opts) if compact_preview` runs the dry run, `Ok(_) if compact_arm` shows the confirmation
row, and the last arm compacts. The existing UI test clicks *Compact now…* and *Cancel*, and
the other tests call `run_compaction` directly. So three mutants survived:

* the *Preview* guard replaced by `false`: *Preview* falls through to the last arm and
  **compacts for real, without asking**;
* the confirmation guard replaced by `true`: the confirming *Compact* only shows the
  confirmation again, so the app can never compact;
* the `!` in front of `history_all` deleted: the date box is live while *All of it* is
  chosen, and dead when *Older than* is.

**Why it is not a product defect.** The code is correct: the new test passes on it.

**Fix.** `preview_writes_nothing_and_only_the_confirmed_compact_compacts` drives the real
Config screen through `egui_kittest`.

1. It clicks *Preview* and checks two things: the status line reports what would be freed,
   and the vault still has exactly as many reclaimable bytes as before.
2. It clicks *Compact now…* and checks that nothing was written.
3. It clicks *Compact*, then checks the status reads `Compacted: freed …` and nothing is
   left to reclaim.
4. It checks the date box is disabled under *All of it*, and enabled once *Older than* is
   clicked.

All three mutants are now caught. Commit `b23e7fd`.

### T-3 — The compaction summary's size formatting had no test (test coverage; no product defect)

**What happened.** `size_text` turns a byte count into the `12.3 KiB` that the preview and
the result report. No test checked its output, so 18 mutants survived. They range from an
empty string to a panic: with `unit + 1 <= UNITS.len()`, a terabyte of leftover blocks
indexes past the last unit.

**Fix.** `sizes_are_shown_in_the_largest_unit_that_keeps_them_readable` checks a table of
cases:

* each unit boundary;
* 1 TiB, which stays in GiB, the largest unit;
* `u64::MAX`.

`size_text` became `pub(super)` so the GUI tests can call it. All 18 mutants are now caught.
Commit `e271f14`.

### T-4 — No test ran `crashop verify`, the power-loss run's verdict (test coverage; no product defect)

**What happened.** `tests/dmflakey_powerloss.sh` is the only check that sees a missing
`fsync`. It cuts power under a real filesystem, through device-mapper's `dm-flakey`, then
judges each trial by the exit status of `vaultis-testkit crashop verify`. That command opens
the vault and compares the referenced document with the committed one. No test ran `verify`
itself, because the crash tests reopen the vault in their own process. So flipping its
comparison (`!=` → `==`) survived. This round moved the code from `main.rs` into the
test-only binary, which is how the mutation run reached it. It was untested before the move
too.

**Why it matters, and why it is not a product defect.** `verify` ships nowhere and is
correct. But a `verify` that passed everything would make the power-loss run report success
whatever the disk held. The run is root-only and manual, so nothing else would catch that.

**Fix.** `verify_passes_doc_one_and_fails_any_other_document` checks both directions. A
freshly set-up vault verifies. A vault whose referenced document is doc-two, after a clean
merge, does not. Commit `f4d65b5`.

### T-5 — The app's refusal to update a vault from itself lost its only test with the command line (test coverage; no product defect)

**What happened.** The command line and the app each refused to update a vault from itself,
both by comparing canonical paths. Only the command line's copy had a test
(`update_from_cli_refuses_same_vault`), and that test went with the command line. The app's
copy, `same_vault_path`, runs before *Update from another vault* opens the source, and it had
never been tested. The deletion review checked every removed test for behaviour the app
still has, and this was the only such behaviour with no other test.

**Why it is not a product defect.** The guard is correct: the new test passes on it.

**Fix.** `merge_preview_refuses_the_open_vault_itself` previews an update from the open
vault's own folder, using the vault's real passwords. It spells the folder two ways: as
given, and through `..`. `Path` equality ignores `.` components but not `..`, so only the
canonical comparison sees the second spelling as the same folder. Both must be refused
before the source is opened, and the typed passwords must be wiped. Two negative controls
make the test fail: removing the guard (it fails on the first spelling), and comparing raw
paths (it fails on the second). Commit `c176182`.

---

## Surviving mutants, classified

The run covered the code-only diff of both commits (`git diff cb94bfb a4e1e29 -- '*.rs'`, with
the 69 hunks that add no code line dropped, because comment edits and pure deletions yield no
mutants; 59 hunks remain). It ran in two batches. The
first had default features and left out the test-only binary: **68 mutants: 41 caught,
22 missed, 5 unviable, 0 timeouts**. The second covered `vaultis-testkit`'s 17 mutants with
`--features vaultis/fault-injection`, the only build that contains it, testing against the
two test binaries that run it: **17 mutants: 10 caught, 7 missed, 0 unviable, 0 timeouts**.

| Survivors | Class | Disposition |
|---|---|---|
| `KdfRequest::from_env` → `Default::default()` | test gap | **T-1**, fixed; caught on re-run |
| `ui_config`: the *Preview* guard → `false`; the confirmation guard → `true`; `delete !` before `history_all` in the date box's `add_enabled` | test gap | **T-2**, fixed; all three caught on re-run |
| `size_text` (18): its body → `String::new()` and → `"xyzzy"`; every comparison and arithmetic operator in it | test gap | **T-3**, fixed; all 18 caught on re-run |
| `crashop`: `!=` → `==` in `verify`'s document comparison | test gap: no test ran `verify`, which only the power-loss script runs | **T-4**, fixed; caught on re-run |
| `crashop` (6): `*` → `+` and `*` → `/` in `64 * 1024`, at each of the three `set_volume_max_size` calls | equivalent: `set_volume_max_size` raises anything below its 64 KiB floor to the floor, so `64 + 1024` and `64 / 1024` give the same 64 KiB volume | not a gap. The comment above the calls says the value is the floor |
| unviable (5): `resolve_interactive` → `Ok(Default::default())`; `serialize_secret_json` → four `Zeroizing` constructions | tool artifacts: `Interactive` has no `Default`, and the four expressions do not type-check | — |

---

## Leads chased and refuted

* **An armed compaction carried into another vault.** `reset_per_vault_ui_state` clears an
  armed account delete but not an armed compaction, which looked like the codebase's usual
  guard asymmetry. It is not reachable. The Config screen is entered only from the top bar,
  which disarms (`gui.rs`, `go_config`), or by returning from the same session's *Update from
  another vault* screen. Every path that drops a vault lands on the unlock screen, and the way
  back to Config is the top bar. The panel itself renders only in edit mode, and
  `OpenVault::compact` refuses a read-only handle in the core.
* **A remaining path losing its guard with the command line.**
  * *Backup:* writable and read-only sessions both go through `OpenVault::backup`, which ends
    in `backup_snapshot`. That refuses a pending rekey, a symlinked `vault.pmv` and a symlinked
    destination. A read-only session takes the lock for the copy, and gets `Locked` while a
    writer holds it (tested, and the lock-file and symlink tests now go through sessions).
  * *Untrusted input:* `is_safe_blob_id` and `is_safe_doc_path` still run on every merge
    source (`merge_from.rs`).
  * *Reserved names:* `doc_tree_relpath` still builds every document export's path
    (`export_document_into`). It now has its own direct test, because the agreement test with
    the command line's copy went with that copy.
  * *Exports:* `checked_export_dir` guards the CSV export, the document export and the
    export-directory setting. `dest_inside` guards the compaction pre-backup.
* **Production code left with no caller.** A scan of every `pub fn` in `vaultis-core` for
  callers outside tests found one the command line alone had used: `partition_entries`, now
  `#[cfg(test)]`. `export_document` and `has_document` have no production caller either, but
  had none before this round. That is pre-existing; it is noted here and left alone.
  `cargo public-api` confirms the shape: the core only loses items (the removed functions,
  plus the four helpers made crate-private), and the FFI is byte-identical.
* **Backup now lacking the compaction pre-backup's inside-the-vault check.** Real, but
  nothing was lost: the command line's plain `backup` had no such check either. The check
  exists for compaction because there, a backup inside the vault folder would sit in the tree
  being rewritten. A plain backup copies only `vault.pmv`, `manifest/` and `volume/`, so a
  backup folder elsewhere inside the vault folder is not swept into the next one. This is
  unchanged this round. The handler's comment still warned against the deleted free
  `backup()`, and `HARDENING.md`'s R-9 row still said the command line used it. Both are
  corrected (`e9f604b`).
* **A crash in the middle of an app compaction.** The app calls the same
  `OpenVault::compact` the command line did.
  * *Volume compaction* stages a full rewrite and swaps it in, as a password change does.
    Five force-kill tests abort it at each step of the commit (`force_kill_mid_compact_*`,
    `force_kill_during_compact_staging_*`, `multi_partition_compact_*`). Each one recovers
    to either the old vault or the compacted one, with every document intact.
  * *History-only compaction* is an ordinary atomic save. If that save fails, the handle is
    poisoned to read-only and the app returns to the unlock screen
    (`a_failed_compaction_returns_to_the_unlock_screen_and_keeps_the_vault`, fault
    injection).
* **A deleted test taking the only coverage of something the app still does.** The test lists
  of `cb94bfb` and `a4e1e29` differ by 64 removed and 24 added tests. Every removed test was
  traced to what it covered:
  * 43 tested code that is gone, and went with it: command-line parsing, the plaintext tree
    export and import, the JSON dump, or the command line's own copies of shared code.
  * 4 (`dest_inside_*`) moved, under the same names, into the library.
  * 16 test a behaviour that remains, and another test covers each of them. For 13 of them,
    that test was added this round:
    * the compaction panel's tests;
    * `command_line.rs`, for `--version`, `--help` and stray arguments;
    * `pending_rekey_blocks_backup`;
    * `unique_export_path_never_returns_an_existing_file`;
    * the direct `doc_tree_relpath` test.

    The other three were already covered: by the core's backup tests, by the older-vault
    safety-copy notice, and by update-from's preview-then-apply.
  * 1 had no other test: the same-vault refusal, now **T-5**.

  `mut_read_bounded_cap_boundary` looked like another, but it tested `tree.rs`'s own reader.
  The shared `read_bounded_nofollow` keeps the tests round 2 gave it.
* **Backup now lacking the compaction pre-backup's inside-the-vault check.** Real, but
  nothing was lost: the command line's plain `backup` had no such check either. The check
  exists for compaction because there, a backup inside the vault folder would sit in the tree
  being rewritten. A plain backup copies only `vault.pmv`, `manifest/` and `volume/`, so a
  backup folder elsewhere inside the vault folder is not swept into the next one. This is
  unchanged this round. The handler's comment still warned against the deleted free
  `backup()`, and `HARDENING.md`'s R-9 row still said the command line used it. Both are
  corrected (`e9f604b`).
* **A crash in the middle of an app compaction.** The app calls the same
  `OpenVault::compact` the command line did.
  * *Volume compaction* stages a full rewrite and swaps it in, as a password change does.
    Five force-kill tests abort it at each step of the commit (`force_kill_mid_compact_*`,
    `force_kill_during_compact_staging_*`, `multi_partition_compact_*`). Each one recovers
    to either the old vault or the compacted one, with every document intact.
  * *History-only compaction* is an ordinary atomic save. If that save fails, the handle is
    poisoned to read-only and the app returns to the unlock screen
    (`a_failed_compaction_returns_to_the_unlock_screen_and_keeps_the_vault`, fault
    injection).
* **A deleted test taking the only coverage of something the app still does.** The test lists
  of `cb94bfb` and `a4e1e29` differ by 64 removed and 24 added tests. Every removed test was
  traced to what it covered:
  * 44 tested command-line parsing, the plaintext tree export and import, or the JSON dump,
    and went with them.
  * 4 (`dest_inside_*`) moved, under the same names, into the library.
  * 15 have an app-side test of the same behaviour. Examples: the older-vault safety-copy
    notice, `--version` and `--help`, update-from's dry run then apply, and the default
    backup destination. Three of those app-side tests were added this round:
    `pending_rekey_blocks_backup`, `unique_export_path_never_returns_an_existing_file`, and
    the direct `doc_tree_relpath` test.
  * 1 is the exception: the same-vault refusal, now **T-5**.

  `mut_read_bounded_cap_boundary` looked like another, but it tested `tree.rs`'s own reader.
  The shared `read_bounded_nofollow` keeps the tests round 2 gave it.
* **The test-only binary shipping.** `vaultis-testkit` declares
  `required-features = ["fault-injection"]`. A verbose release build of `-p vaultis --bins`
  compiles only `vaultis_gui`, and a fresh release target directory holds no other binary.
  No packaging path turns the feature on: both builds in `release.yml` are
  `cargo build --release -p vaultis --bins`. Only clippy, coverage and the test matrix use
  `--all-features` or `fault-injection`, and none of them produce a shipped artifact.
* **A Windows user losing the KDF warning.** Real, but fixed in the same commit, so no
  shipped version has it: `KdfRequest` puts the note in the status line. Tests cover every
  branch. Two negative controls fail as they should: creating with the default cost instead
  of the requested one, and dropping the note.
* **The installer deleting the wrong file.** The removal is a fixed list, `vaultis.exe` and
  `vaultis-version.txt`. It touches only leaf files in the install folder, only those the
  package being installed does not ship, and only after a copy is kept in `previous\`. Its
  real code, extracted from `get_vaultis.bat`, was run under PowerShell through six
  scenarios:
  1. an old install;
  2. a new install;
  3. a stale console program next to a version file;
  4. a downgrade to a package that still ships `vaultis.exe`;
  5. a fresh install;
  6. a hostile version file.

  The previous installer fails 9 of those checks. A planted version file is cut to printable
  ASCII, at most 64 characters, before it is printed.
* **A release without its version file.** `release.yml` throws if it cannot read the crate
  version, and the staging step fails the release if `vaultis-version.txt` is missing. The
  extraction was run locally against both an LF and a CRLF checkout.
* **Old subcommand names becoming vault paths.** `vaultis-gui decrypt` treats `decrypt` as a
  vault directory, as `vaultis-gui` always did. The subcommands lived only in the deleted
  binary.
* **The KDF note as a display-injection vector.** The value comes from the user's own
  environment, never from a file or a vault, so it is not attacker-controlled under the
  threat model. It is also `Debug`-escaped.
* **`--help`/`--version` panicking on Windows, where the GUI-subsystem app has no console.**
  Rust's standard library treats writes to a missing standard handle as successful. This is
  unchanged: `vaultis-gui` always answered both, and CI's Windows job runs `--help`.

---

## Verification

| Check | Result |
|---|---|
| `cargo clippy --workspace --all-targets --all-features -D warnings` | clean, on `a4e1e29` and on the final tree |
| The matrix, `scripts/test.sh` (nextest, each configuration in its own target directory), tree of `a4e1e29` | default **619**; fault-injection **628**; release **619**; mobile feature set **408** core + **37** FFI; **0 failed**. The 1 skipped per desktop configuration is the `#[ignore]`d TSan reproducer |
| The same, on the final tree (the five fixes, `e9f604b` and these reports) | default **623**; fault-injection **633**; release **623**; mobile feature set **408** core + **37** FFI; clippy clean; **0 failed**. The desktop configurations gain the four new GUI and library tests, and fault-injection also gains T-4's crash test |
| Plain `cargo test --workspace --all-targets` (tests sharing a process), final tree | **623 passed, 0 failed**, 1 ignored |
| Lock pair: `single_writer` (feature on) / `no_op_lock` (feature off) | 1 + 1 passed |
| Test lists vs `cb94bfb` | 64 removed, 24 added, every one accounted for (*Leads*: the deletion review); 659 − 64 + 24 = 619 |
| `cargo public-api` vs `cb94bfb` | `vaultis-core` only loses items. These were deleted: `export`, `export_documents`, `export_manifests`, `export_tree`, `import_tree`, the free `backup`, `VaultError::NoSuchPartition`, `DecryptedDoc`. These are no longer public: `display_safe`, `is_windows_reserved_name`, `doc_tree_relpath` and `serialize_secret_json` (crate-private), and `partition_entries` (test-only). Nothing was added. `vaultis-ffi`: identical |
| `cargo audit` / `cargo deny check` | **0 vulnerabilities** (508 crates, 11 fewer than round 2); `advisories ok, bans ok, licenses ok, sources ok`. Same 4 unmaintained notices; `cargo deny` still warns `advisory-not-detected` for its RUSTSEC-2026-0192 (`ttf-parser`) ignore entry |
| `cargo machete` | no unused dependency |
| `cargo mutants`, code-only diff, default features, test-only binary excluded | **complete**: 68 mutants, 41 caught, 22 missed, 5 unviable, 0 timeouts; classified above |
| `cargo mutants`, `vaultis-testkit`, `--features vaultis/fault-injection` | **complete**: 17 mutants, 10 caught, 7 missed, 0 unviable, 0 timeouts |
| Re-run of the 29 survivors after the fixes, fault injection on | **23 caught, 6 missed, 0 timeouts.** Every gap mutant is caught: T-1's 1, T-2's 3, T-3's 18, T-4's 1. The 6 missed are the equivalent `64 * 1024` mutants |
| Negative controls by hand | T-1: with `from_env` → `Default::default()`, the test fails (the child reads `KdfRequest { mib: None, t_cost: None }`). T-5: the test fails with the guard removed, and with a raw path comparison |
| Fuzzing: 6 targets, 120 s each, beside the sanitizer builds; `merge_from` again for 600 s | **70,777,074 executions, 0 crash artifacts**: `parse_header` 54,725,097; `parse_frame` 11,377,711; `parse_manifest` 4,106,960; `doc_paths` 459,446; `scan_volume` 89,711; `merge_from` 1,927 + 16,222 |
| `get_vaultis.bat`'s upgrade step, extracted and run under PowerShell 7.7 (Linux) | six scenarios pass; the previous installer fails 9 of their checks |
| `scripts/windows-setup-tests/prep-and-run.ps1` | parses; PSScriptAnalyzer 0 findings (`PSAvoidUsingWriteHost` excluded) |
| `release.yml`'s version extraction, under pwsh, LF and CRLF checkouts | `0.7.0` both |
| `bash -n` on the changed scripts; the CI YAML | parse |

The sanitizer, memory-residue, Kani, reproducible-build and dependency-trust checks are in
[`AUDIT_2026-12-13_round3_deep.md`](AUDIT_2026-12-13_round3_deep.md).

---

## Not run, or partial

* **`cargo fmt --check`.** Not run: the project is hand-formatted and CI has no `fmt` gate,
  the same as every round.
* **No Windows or macOS host.** The installer's upgrade step ran under PowerShell 7.7 on
  Linux, extracted from `get_vaultis.bat`. It did not run under `cmd.exe` and Windows
  PowerShell 5.1, which is where it runs for real, and the Windows Sandbox kit in
  `scripts/windows-setup-tests/` was not run. CI's Windows and macOS jobs build and
  smoke-test the app on push.
* **The power-loss run** (`tests/dmflakey_powerloss.sh`) needs root and was not run. Its
  verdict now has a test (T-4).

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

# test lists and public API, against a worktree of the base commit
cargo nextest list --workspace > new.txt          # and in `git worktree add … cb94bfb`
cargo public-api -p vaultis-core > new-api.txt    # likewise, then diff each pair

# mutation testing on the code-only diff (hunks that add no code line dropped), copies off tmpfs
git diff cb94bfb a4e1e29 -- '*.rs' > round.diff
TMPDIR=$HOME/.cache/mutants-tmp cargo mutants --gitignore true --in-diff round.diff \
    --exclude crates/vaultis-desktop/src/bin/vaultis-testkit.rs --timeout 300 --test-tool nextest
TMPDIR=$HOME/.cache/mutants-tmp cargo mutants --gitignore true --in-diff round.diff \
    -f crates/vaultis-desktop/src/bin/vaultis-testkit.rs --features vaultis/fault-injection \
    --timeout 300 --test-tool nextest -- --test crash_recovery --test lock_cross_process
# after the fixes: the survivors by name (`--re '^(…)$'` over missed.txt), fault injection on

# fuzzing, 120 s per target, then merge_from for 600 s
(cd fuzz && cargo +nightly fuzz build && for t in parse_header parse_frame parse_manifest \
    scan_volume doc_paths merge_from; do
  cargo +nightly fuzz run "$t" -- -max_total_time=120 -print_final_stats=1; done)
(cd fuzz && cargo +nightly fuzz run merge_from -- -max_total_time=600 -print_final_stats=1)
```

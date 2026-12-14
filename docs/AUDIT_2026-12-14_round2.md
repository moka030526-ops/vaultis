# Audit — 2026-12-14, round 2: the fixes after 0.8.0

**Scope.** The five commits after `f3930c5`, and the commit that releases them as 0.8.1:

| Commit | Change | From |
|---|---|---|
| `a96749b` | Windows: build with Control Flow Guard, and a checker that reads the protections from the built program | L-1 |
| `07705c0` | Windows: link with `/Brepro`, so two builds of one commit are byte-identical | L-2 |
| `7c21dfc` | Linux installer: examples that name a release with a Linux package | the 0.8.0 post-release slip |
| `7d8febf` | Windows: `vaultis-gui.exe` carries the vaultis icon | the owner's request |
| `bec953a` | Linux: the window's application ID names its launcher | the same request, for Linux |
| `4b41386` | Release 0.8.1: the version and the changelog | the owner's go-ahead |

What changed:

* A new checker, `scripts/check-windows-exe.ps1`, run by CI and the release.
* A new build script for the desktop crate, `crates/vaultis-desktop/build.rs`.
* `.cargo/config.toml`'s Windows flags.
* One expression and one function in the GUI, with a test.
* Five strings in the installer, and one harness check.
* The version, 0.8.0 to 0.8.1, and the changelog.

The core crate's code and the dependencies did not change.

**This round went after three questions:**

* Do the fixes do what they claim on the real Windows build: the PE flags, the function
  table, byte-identical builds, the icon?
* Do they disturb anything else: the Linux and Mac programs, the installer's safety
  checks?
* Would the new checks catch a regression? Each was run against a negative control.

**Threat model:** unchanged from [`THREAT_MODEL.md`](THREAT_MODEL.md).

**Result: the five changes hold, and nothing new was found.**

* **L-1, Control Flow Guard.** Fixed, and confirmed on a real Windows machine: the owner
  opened a vault and saved a password with the `7c21dfc` build.
* **L-2, reproducible builds.** Fixed: two release runs built byte-identical Windows
  programs, at `7c21dfc` and again at `bec953a`, with the icon inside.
* **The installer slip.** Fixed, with a check the published installer fails.
* **The Windows icon.** Confirmed on the owner's Windows machine: Explorer shows it, and
  the program opens.

Two things were not seen working here: the application ID on a Linux desktop, and the Mac.

---

## The fixes, checked

### L-1 — Control Flow Guard (`a96749b`)

`.cargo/config.toml` adds `"-C", "control-flow-guard"` to the same `rustflags` list as
`+crt-static`, as L-1 required. Both workflows now run `scripts/check-windows-exe.ps1` on
the program they build. It reads, from the file itself:

* the GUI subsystem;
* `HIGH_ENTROPY_VA`, `DYNAMIC_BASE`, `NX_COMPAT` and `GUARD_CF`;
* the load configuration's `CF_INSTRUMENTED` and `CF_FUNCTION_TABLE_PRESENT`, and a
  non-empty function table.

**The checker was tested before it was trusted:**

* On the published 0.8.0 program it fails, naming exactly the three missing CFG fields
  that `pefile` reports.
* On a copy patched at `pefile`'s offsets (`GUARD_CF`, the table flag, and a planted count
  of 4321) it passes, and reads back 4321. So its offset arithmetic agrees with `pefile`'s.

**On the real build** (release dry runs 49298153067 and 49298164099, `7c21dfc`):

| | 0.8.0 | `7c21dfc` |
|---|---|---|
| `DllCharacteristics` | `0x8160` | `0xc160`: `GUARD_CF` added |
| Load config `GuardFlags` | `0x00000100` | `0x10017500`: instrumented, function table, long-jump table |
| CFG function table | none | 5,070 functions |
| Imports | 18 system DLLs | the same 18 |
| Size | 15,760,384 bytes | 15,804,416 bytes |

**Ran on Windows under CFG:**

* CI's `vaultis-gui.exe --help`.
* The release job's `seed_sample_vault`, which derives keys, encrypts and writes a vault.
* The owner's run of the `7c21dfc` package on a Windows PC: it opened a vault and saved a
  password. That covers the window, the graphics, unlocking and writing.

**The coverage bound:** Rust's prebuilt standard library is not compiled with CFG, so
indirect calls made *inside* it go unchecked. Its functions must still be valid call
targets. For an object without CFG data, the conservative rule is to treat every function
it is relocated against as address-taken. lld's COFF linker does so in its source;
Microsoft's linker was not read, but the runs on Windows above are consistent with it.
Instrumenting the standard library too would need `-Zbuild-std`, a nightly feature, for
every release. It was not adopted.

### L-2 — `/Brepro` (`07705c0`)

`"-C", "link-arg=/Brepro"` joins the same list. The linker marks such a program with a
REPRO entry (type 16) in the debug directory, and the checker now requires one. The
published 0.8.0 program has none and fails; the `7c21dfc` build has debug entries
`[2, 12, 13, 16]`.

Two dry runs of `7c21dfc` built byte-identical Windows programs (`ad8a36c0…`). Two dry
runs of `bec953a` did too (`aa3b3428…`), with the icon resource inside. `DESIGN.md` §9.15
now says the Windows program is reproducible from 0.8.1.

### The installer's example release (`7c21dfc`)

All five `v0.4.0` examples in the installer's bash half now say `v0.8.0`, which has a
package for every platform. The edit was made as bytes: the file keeps its 1,023 CRLF line
endings, and the diff is those five lines.

The harness gains a check, now 73: the summary's example must be v0.8.0 or later.

* The fixed installer passes 73 of 73.
* The published 0.8.0 installer fails exactly that check, 72 passed and 1 failed.
* The mutation kit still catches all 12 of the installer's safety checks switched off.

### The Windows icon (`7d8febf`)

Explorer showed a generic icon because `vaultis-gui.exe` had no resource section at all.
The icon on the shortcuts comes from the separate `.ico` files. The one on the window
comes from the PNG the app sets at runtime.

**How it is built.** `build.rs`, for Windows MSVC targets only, packs
`packaging/icons/vaultis-locked.ico` into a compiled resource file: six `RT_ICON` images
and one `RT_GROUP_ICON`. It links the file into `vaultis-gui`. Microsoft's linker reads a
`.res` file directly, and an icon's `.res` is a re-packing of the `.ico`. So the script
writes it itself, with no resource compiler and no new dependency.

**Checked before the CI build:**

* `rust-lld -flavor link` linked the `.res` into a resource-only DLL. `pefile` rebuilt an
  `.ico` from it that is byte-identical to the original, all six images, 16 to 256 pixels.
* The checker's new icon test fails the `7c21dfc` build, which has no resources. It passes
  that DLL.

**Checked on the real build** (dry runs 49305400961 and 49305411129):

* The checker passes: GUI subsystem, ASLR with high entropy, DEP, CFG with 5,070
  functions, `/Brepro`, and the icon.
* The icon rebuilt from the program is byte-identical to `vaultis-locked.ico`.
* The two runs' programs are byte-identical.

**On Windows**, the owner ran the package of dry run 49305400961 and reported both checks
good: Explorer shows the vaultis icon for `vaultis-gui.exe`, and the program opens.

**On other platforms the script only prints `rerun-if-changed`.** Its presence still
changes the Linux program's bytes, because cargo hashes a crate that has a build script
differently. A build of the same tree with an empty `fn main() {}` build script gives the
same Linux program as the icon script, `14041bdd…`. So the icon code itself changes
nothing there.

### The Linux application ID (`bec953a`)

The window now gives the desktop the application ID `vaultis`, or `vaultis-edit` in edit
mode. These are the file names of the two launchers `install-shortcuts.sh` writes.
Wayland desktops match a running window to the launcher named after its ID, and show
that launcher's icon and name. eframe's documentation of the field says the same.

**The test.** `app_ids_name_the_linux_launchers` reads `install-shortcuts.sh` and fails if a
launcher and its ID drift apart. Two negative controls failed it: renaming the Edit
launcher in the script, and changing the edit-mode ID.

**Mutation testing** on the diff found 4 mutants:

* Caught: both `app_id` mutants.
* Missed: two in `gui::run`, which builds and starts the window. No headless test can
  reach it; it is the class `HARDENING.md` §4.2 accepts and `AUDIT_2026-10-10.md` records.

### The release commit (`4b41386`)

Like 0.8.0's (`5b084d2`), it changes the version in the three crates' manifests and both
lockfiles, and adds the changelog's 0.8.1 entry. Nothing else.

The version is more than a label. The core stamps it into every vault it writes
(`APP_VERSION`), and a writable open compares the stamp with its own version:

* 0.8.1 takes the usual safety copy before its first change to a 0.8.0 vault.
* 0.8.0 opens a vault saved by 0.8.1 read-only, and refuses to write to it.

The changelog entry says both, as 0.8.0's did. `scripts/release-compat/run.sh v0.8.0`
checked both against real builds of the published 0.8.0 and of the release commit: **35
passed, 0 failed**. In order:

* 0.8.0 makes a vault.
* 0.8.1 opens it read-only, writing nothing and copying nothing.
* 0.8.1 opens it for editing: one verified safety copy first, and no second copy on a
  later edit.
* 0.8.1 compacts it and trims its history, and 0.8.0 still reads it identically.
* 0.8.0's attempts to edit or compact it are refused as `NewerVault`, and the vault's
  files are unchanged.
* A vault made from scratch by 0.8.1 is stamped 0.8.1.
* Both builds refuse a wrong password.

On the release commit the test matrix passed as at `bec953a`, and the program reports
`vaultis 0.8.1`.

The release run builds the three packages and publishes only after all three platform
jobs pass. The Windows job runs the checker on the program it ships.

---

## Leads chased and refuted

1. **CFG could break a call Windows makes into vaultis**, such as the window procedure,
   COM interfaces or a thread start. Not seen: three runs on Windows under CFG did not
   fault. Those were the owner's (window, graphics, unlock, save), CI's `--help`, and the
   release job's vault seeding. The accessibility path, which Narrator drives, was not
   exercised (*Not run*).
2. **The uninstrumented standard library could hold call targets CFG does not know.**
   Not seen. A thread start or a callback the table lacked would fault on the first call,
   and none did in the three runs above. The conservative linker rule (above) explains
   why. The cost is that calls *inside* the standard library are unchecked: the bound.
3. **`/Brepro` might not cover the resource section.** It does: the icon build is
   byte-identical across two runs.
4. **A `RUSTFLAGS` environment variable would replace the config list** and silently drop
   all three flags. That still holds, but the checker would now fail CI and the release.
5. **The build script runs on every platform.** It does, and elsewhere it only prints
   `rerun-if-changed`. The empty-script build shows the icon code changes no Linux byte.
6. **The application ID on X11.** egui-winit 0.34.3 passes it to Wayland only. X11
   desktops show the window icon vaultis already sets (`_NET_WM_ICON`), so they are
   unaffected. Not observed on a desktop.
7. **The Mac's `v0.4.0` example changed too.** It was valid there, and `v0.8.0` has a Mac
   package. The change keeps one example across the bash half.
8. **A stale comment.** `release.yml` said CI never links a Windows build. CI's Windows
   job has linked one for some time, so the comment is gone (`a96749b`).
9. **An error in the 0.8.0 audit.** L-1's fix list said "CI's Windows test job then runs
   the suite instrumented". CI has no Windows test job: its Windows job builds the release
   program and runs `--help`. Corrected there.

---

## Verification

| Check | Result |
|---|---|
| Release dry runs, `7c21dfc` | 49298153067, 49298164099: every job green; Windows programs byte-identical (`ad8a36c0…`); Linux programs `471ccb4a…`, identical to the published 0.8.0's; Mac programs differ in 62 bytes, all inside the code signatures |
| Release dry runs, `bec953a` | 49305400961, 49305411129: Windows programs byte-identical (`aa3b3428…`) with the icon; Linux programs byte-identical (`30d7a25d…`), highest symbol `GLIBC_2.35`, PIE, full RELRO, stripped; Mac programs differ in 64 bytes, all inside the code signatures. GitHub gave one Mac job no runner; its re-run built the second |
| CI | `7c21dfc`: 10 of 11 jobs green; GitHub never assigned the macOS job a runner ("not acquired by Runner of type hosted"), and its re-run passed. `bec953a`: 11 of 11, the Windows job running the full checker. `4b41386`: 10 of 11 green when the release was tagged; GitHub had not yet given the macOS job a runner, and CodeQL's Rust analysis was still running. Both passed at `bec953a`, whose code the release commit shares |
| Owner on Windows | the `7c21dfc` package (49298153067): opened a vault and saved a password. The `bec953a` package (49305400961): Explorer shows the icon, and the program opens |
| Test matrix, `bec953a` | clippy clean; default 624 passed, 1 skipped; mobile 408 + 37; fault 634, 1 skipped; release 624, 1 skipped |
| Release commit `4b41386` | test matrix: default 624 passed, 1 skipped; mobile 408 + 37; fault 634, 1 skipped; release 624, 1 skipped; clippy clean. Upgrade check against the published 0.8.0: 35 passed, 0 failed |
| Installer harness | 73 of 73; the published installer fails the new check alone; mutation kit 12 of 12 caught |
| Lints | actionlint: the same 3 findings as `v0.7.0`, none new; shellcheck clean on the harness and the installer's bash half; PSScriptAnalyzer: 0 findings on the checker |
| Mutation testing | 4 mutants over the Rust diff: 2 caught, 2 missed in `gui::run` (accepted class) |

---

## Not run

* **The checks after publishing**, on the published 0.8.1 packages and installers, at the
  owner's request. 0.8.0's are in `f3930c5`.
* **A dry run of the release commit, and the deep audit's measurements on it.** It
  changes version numbers only. The test matrix, the upgrade check and CI ran on it.
* **CI's macOS job and CodeQL's Rust analysis on the release commit, before the tag.**
  The release was tagged while GitHub had not yet given the macOS job a runner (above).
* **The application ID on a Linux desktop.** This machine has no desktop session.
* **Narrator, or any UI Automation client, against the CFG build.**
* **A Mac, a Windows host here, the Windows Sandbox kit, the power-loss run** (needs root),
  and **`cargo fmt --check`** (the project is hand-formatted), as in every round.
* **`-Zbuild-std` for a fully instrumented standard library.** Deliberately not adopted
  (above).

---

## Reproduction appendix

```bash
# the checker, on any Windows program
pwsh scripts/check-windows-exe.ps1 path/to/vaultis-gui.exe

# the release builds: two dry runs of one commit, then compare their programs
gh workflow run release.yml --ref main; gh workflow run release.yml --ref main
gh run download RUN_ID -n vaultis-windows-x86_64 -D run1      # and RUN_ID_2 into run2
unzip -q run1/*.zip -d x1 && unzip -q run2/*.zip -d x2 && cmp x1/vaultis-gui.exe x2/vaultis-gui.exe

# the installer: the harness, and its safety checks switched off one at a time
scripts/linux-installer-tests/run.sh vaultis-v0.8.0-linux-x86_64.tar.gz
scripts/linux-installer-tests/mutants.sh vaultis-v0.8.0-linux-x86_64.tar.gz

# the upgrade rule, between real builds of the published release and the release commit
scripts/release-compat/run.sh v0.8.0

# mutants over the Rust diff; --gitignore keeps .audit/ (tens of GB) out of the copy
git diff 7c21dfc bec953a -- '*.rs' > /tmp/round.diff
TMPDIR=$HOME/.cache/mutants-tmp cargo mutants --in-diff /tmp/round.diff --gitignore true
```

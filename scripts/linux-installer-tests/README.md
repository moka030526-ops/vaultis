# Linux installer tests

`get_vaultis.bat` is also a bash script, and on Linux it installs the release's Linux
package. These scripts test that path end to end on a Linux machine, without GitHub and
without touching your own home folder.

* **`run.sh PACKAGE [WORK_DIR]`**: 11 scenarios, 72 checks. A `curl` stand-in serves a
  fake GitHub. The package you give is the latest release (`v0.8.0`). Beside it are an
  older release whose program keeps running through the upgrade, and releases broken one
  way each: no checksum, a wrong checksum, a symbolic link inside, the wrong layout, no
  Linux package. Every scenario installs under its own throwaway `HOME`. Together they cover:
  * a fresh install and its launchers;
  * an upgrade with the old program running and a vault, `prefs.json` and other files
    beside it, and `previous/`;
  * the refusals: vault folders, a folder where the package puts a file, other processors,
    musl, glibc older than 2.35;
  * a symbolic link at the program's path, and the Desktop copies of the launchers;
  * the folder rules shared with the Windows installer;
  * the macOS path, with stand-ins for the Mac tools.
* **`mutants.sh PACKAGE [WORK_DIR]`**: switches off each of the installer's safety checks in
  turn (`mutate.py` writes one copy per check) and confirms that `run.sh` fails on every
  copy. A copy that passes is a check nothing tests.

Get a package from a release, or from a dry run of the release workflow:

```bash
gh run download RUN_ID -n vaultis-linux-x86_64 -D /tmp/pkg
scripts/linux-installer-tests/run.sh /tmp/pkg/vaultis-*-linux-x86_64.tar.gz
scripts/linux-installer-tests/mutants.sh /tmp/pkg/vaultis-*-linux-x86_64.tar.gz
```

The fake releases are tagged `v0.8.0`, `v0.7.9` and `v0.6.x` whatever the package's own
version is: the checks compare the package's `vaultis-version.txt` with what its program
prints, not with the tag. When the installer's text changes, `mutate.py` may stop with the
name of an entry that no longer matches; update that entry to the check it describes.

Not covered: the real GitHub, a real Mac (the macOS scenario uses stand-ins), and opening
the program's window.

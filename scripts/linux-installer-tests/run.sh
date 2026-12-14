#!/usr/bin/env bash
#
# Runs get_vaultis.bat's bash half on this Linux machine against a fake GitHub: a curl
# stand-in serves the releases API and the downloads from local files. Every scenario runs
# under its own throwaway HOME, so nothing touches your real menus, Desktop or installs.
#
#   scripts/linux-installer-tests/run.sh PACKAGE [WORK_DIR]
#
#   PACKAGE   a Linux package, vaultis-*-linux-x86_64.tar.gz: a release's, or a dry run's
#             (gh run download RUN_ID -n vaultis-linux-x86_64). It is published to the fake
#             GitHub as the latest release, v0.8.0, beside deliberately broken ones.
#   WORK_DIR  where the fake GitHub and the throwaway homes go; emptied first. Defaults to
#             a new temporary folder.
#
# INSTALLER=path overrides the installer under test (mutants.sh uses it). Needs bash, cc,
# tar, zip, unzip and sha256sum; desktop-file-validate is used when present. Prints one
# PASS or FAIL line per check and exits non-zero if any failed.
# Single-quoted checks are deliberate: cond() and the stand-in tools expand them when they
# run, not when they are written.
# shellcheck disable=SC2016,SC2012
set -uo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
INSTALLER=${INSTALLER:-$here/../../get_vaultis.bat}
NEWPKG=$(realpath "${1:?usage: run.sh PACKAGE [WORK_DIR]}")
T=${2:-$(mktemp -d)}
for tool in cc tar zip unzip sha256sum; do
  command -v "$tool" > /dev/null || { echo "run.sh needs $tool"; exit 2; }
done
rm -rf "$T"; mkdir -p "$T"; T=$(cd "$T" && pwd)
# The repository the installer downloads from, as written in it.
REPO_PATH=$(tr -d '\r' < "$INSTALLER" | sed -n 's/^REPO="\(.*\)"$/\1/p' | head -n 1)
[ -n "$REPO_PATH" ] || { echo "could not read REPO= from $INSTALLER"; exit 2; }
pass=0; fail=0
ok()   { pass=$((pass + 1)); echo "  PASS  $*"; }
bad()  { fail=$((fail + 1)); echo "  FAIL  $*"; }
check() { local d=$1; shift; if "$@"; then ok "$d"; else bad "$d"; fi; }
cond() { eval "$1"; }
h() { sha256sum "$1" | cut -c1-64; }

# ---------------------------------------------------------------- the fake GitHub
FAKEBIN=$T/fakebin; mkdir -p "$FAKEBIN"
cat > "$FAKEBIN/curl" <<'EOF'
#!/usr/bin/env bash
out=""; url=""
while [ $# -gt 0 ]; do
  case "$1" in
    -o) out=$2; shift 2 ;;
    -H) shift 2 ;;
    -*) shift ;;
    *) url=$1; shift ;;
  esac
done
echo "$url" >> "$FAKEROOT/curl.log"
path="$FAKEROOT/files/${url#https://}"
[ -f "$path" ] || { echo "curl: (22) The requested URL returned error: 404" >&2; exit 22; }
if [ -n "$out" ]; then cp "$path" "$out"; else cat "$path"; fi
EOF
chmod +x "$FAKEBIN/curl"

FAKEROOT=$T/fakeroot
API=$FAKEROOT/files/api.github.com/repos/$REPO_PATH/releases
DL=$FAKEROOT/files/github.com/$REPO_PATH/releases/download
mkdir -p "$API/tags"

# publish <tag> <latest:yes|no> <file>...   (each file becomes an asset; JSON on one line)
publish() {
  local tag=$1 latest=$2; shift 2
  mkdir -p "$DL/$tag"
  local json="{\"tag_name\":\"$tag\",\"assets\":["; local sep=""
  for f in "$@"; do
    cp "$f" "$DL/$tag/"
    json+="$sep{\"name\":\"${f##*/}\",\"browser_download_url\":\"https://github.com/$REPO_PATH/releases/download/$tag/${f##*/}\"}"
    sep=","
  done
  json+="]}"
  printf '%s' "$json" > "$API/tags/$tag"
  if [ "$latest" = yes ]; then printf '%s' "$json" > "$API/latest"; fi
}

PK=$T/packages; mkdir -p "$PK"
pkg_of() { # <tag> <source folder containing vaultis/> [tar -C dir and member]
  local tag=$1 src=$2 member=${3:-vaultis}
  local f="$PK/$tag/vaultis-$tag-linux-x86_64.tar.gz"
  mkdir -p "$PK/$tag"
  tar -C "$src" -czf "$f" "$member"
  (cd "$PK/$tag" && sha256sum "${f##*/}" > "${f##*/}.sha256")
  echo "$f"
}
# Assets of the other platforms ride along in every release, as in the real ones.
OTHER=$T/other; mkdir -p "$OTHER"
for n in vaultis-X-windows-x86_64.zip vaultis-X-macos-universal.zip; do echo x > "$OTHER/$n"; echo "0  $n" > "$OTHER/$n.sha256"; done
others() { local tag=$1; for n in windows-x86_64.zip macos-universal.zip; do
  cp "$OTHER/vaultis-X-$n" "$PK/vaultis-$tag-$n"; cp "$OTHER/vaultis-X-$n.sha256" "$PK/vaultis-$tag-$n.sha256"
  printf '%s\n' "$PK/vaultis-$tag-$n" "$PK/vaultis-$tag-$n.sha256"; done; }

# v0.8.0: the real package built by the workflow's own steps, as the latest release.
mkdir -p "$PK/v0.8.0"; cp "$NEWPKG" "$PK/v0.8.0/vaultis-v0.8.0-linux-x86_64.tar.gz"
(cd "$PK/v0.8.0" && sha256sum vaultis-v0.8.0-linux-x86_64.tar.gz > vaultis-v0.8.0-linux-x86_64.tar.gz.sha256)
NEWDIR=$T/new-unpacked; mkdir -p "$NEWDIR"; tar -xzf "$NEWPKG" -C "$NEWDIR"
mapfile -t o < <(others v0.8.0)
publish v0.8.0 yes "$PK/v0.8.0/vaultis-v0.8.0-linux-x86_64.tar.gz" "$PK/v0.8.0/vaultis-v0.8.0-linux-x86_64.tar.gz.sha256" "${o[@]}"

# v0.7.9: an "old" package whose program only sleeps, so it can be left running across
# the upgrade. (Not a copy of sleep(1): on some systems that is coreutils' multi-call
# binary, which refuses to run under another name.)
OLDSRC=$T/old-src; cp -a "$NEWDIR" "$OLDSRC"
printf '#include <unistd.h>\nint main(void) { sleep(300); return 0; }\n' > "$T/sleeper.c"
cc -O2 -o "$OLDSRC/vaultis/vaultis-gui" "$T/sleeper.c" || { echo "could not compile the stand-in program"; exit 2; }
printf 'vaultis 0.7.9\n' > "$OLDSRC/vaultis/vaultis-version.txt"
f=$(pkg_of v0.7.9 "$OLDSRC"); publish v0.7.9 no "$f" "$f.sha256"

# Broken releases, one fault each.
f=$(pkg_of v0.6.0-nosha "$NEWDIR"); publish v0.6.0-nosha no "$f"
f=$(pkg_of v0.6.1-badsha "$NEWDIR"); echo "0000000000000000000000000000000000000000000000000000000000000000  x" > "$f.sha256"; publish v0.6.1-badsha no "$f" "$f.sha256"
LINKSRC=$T/link-src; cp -a "$NEWDIR" "$LINKSRC"; ln -s /etc/passwd "$LINKSRC/vaultis/evil"
f=$(pkg_of v0.6.2-symlink "$LINKSRC"); publish v0.6.2-symlink no "$f" "$f.sha256"
f=$(pkg_of v0.6.3-layout "$NEWDIR/vaultis" .); publish v0.6.3-layout no "$f" "$f.sha256"
mapfile -t o < <(others v0.6.4-nolinux); publish v0.6.4-nolinux no "${o[@]}"

# run <home> [shim dir] -- <installer args>   (stdin is not a terminal: no prompt)
run() {
  local home=$1 shim=$2; shift 3
  mkdir -p "$home"; : > "$FAKEROOT/curl.log"
  env -i HOME="$home" PATH="$shim:$FAKEBIN:/usr/bin:/bin" FAKEROOT="$FAKEROOT" LANG=C.UTF-8 \
    bash "$INSTALLER" "$@" < /dev/null > "$home.log" 2>&1
}
has() { grep -qF -- "$2" "$1.log"; }
NOSHIM=$T/noshim; mkdir -p "$NOSHIM"

echo "== S1: fresh install, no arguments: the latest release into ~/.local/opt/vaultis"
H=$T/h1; run "$H" "$NOSHIM" --; rc=$?
D=$H/.local/opt/vaultis
check "exit 0" [ $rc -eq 0 ]
check "program installed and executable" [ -x "$D/vaultis-gui" ]
check "program is the package's" [ "$(h "$D/vaultis-gui")" = "$(h "$NEWDIR/vaultis/vaultis-gui")" ]
for n in vaultis-version.txt vaultis-locked.png vaultis-unlocked.png install-shortcuts.sh get_vaultis.sh sample-vault/vault.pmv; do
  check "installed $n" [ -f "$D/$n" ]; done
check "no previous/ on a fresh install" [ ! -e "$D/previous" ]
check "it runs: --version" [ "$("$D/vaultis-gui" --version)" = "$(cat "$D/vaultis-version.txt")" ]
A=$H/.local/share/applications
check "menu launchers written" cond '[ -f "$A/vaultis.desktop" ] && [ -f "$A/vaultis-edit.desktop" ]'
if command -v desktop-file-validate > /dev/null; then
  check "launchers pass desktop-file-validate" desktop-file-validate "$A/vaultis.desktop" "$A/vaultis-edit.desktop"
else echo "  SKIP  desktop-file-validate is not installed"; fi
check "View launcher runs the installed program" grep -qxF "Exec=\"$D/vaultis-gui\"" "$A/vaultis.desktop"
check "Edit launcher adds --write" grep -qxF "Exec=\"$D/vaultis-gui\" --write" "$A/vaultis-edit.desktop"
check "icons taken from beside the program" cmp -s "$H/.local/share/icons/vaultis/vaultis-locked.png" "$D/vaultis-locked.png"
check "asked the API for the latest release" grep -qx "https://api.github.com/repos/$REPO_PATH/releases/latest" "$FAKEROOT/curl.log"
check "summary printed" has "$H" "vaultis v0.8.0 is installed"
# Linux packages start at v0.8.0: an older example in the summary cannot be followed.
hint=$(sed -n 's/.*specific release:  bash [^ ]* \(v[0-9][0-9.]*\).*/\1/p' "$H.log")
oldest=$(printf '%s\n' v0.8.0 "${hint:-v0}" | sort -V | head -n 1)
check "the summary's example release has a Linux package (v0.8.0 or later)" [ "$oldest" = v0.8.0 ]

echo "== S2: upgrade from v0.7.9 with the old program running, a vault and user files in the folder"
H=$T/h2; D=$H/apps/vaultis
run "$H" "$NOSHIM" -- v0.7.9 "$H/apps"; check "v0.7.9 installed into a vaultis subfolder (exit 0)" cond '[ $? -eq 0 ] && [ -x "$D/vaultis-gui" ]'
check "  ...and nothing written beside it" [ "$(ls -A "$H/apps")" = vaultis ]
mkdir -p "$D/myvault/manifest" "$D/myvault/volume"
head -c 4096 /dev/urandom > "$D/myvault/vault.pmv"; head -c 999 /dev/urandom > "$D/myvault/manifest/manifest.0"
head -c 5000 /dev/urandom > "$D/myvault/volume/vol.0"; echo '{"theme":"dark"}' > "$D/prefs.json"; echo mine > "$D/notes.txt"
echo practice > "$D/sample-vault/practice-edit.txt"
before=$(cd "$D" && sha256sum myvault/vault.pmv myvault/manifest/manifest.0 myvault/volume/vol.0 prefs.json notes.txt)
oldgui=$(h "$D/vaultis-gui")
"$D/vaultis-gui" 300 & pid=$!
sleep 0.3
run "$H" "$NOSHIM" -- "" "$D"; rc=$?
check "upgrade exit 0 while the old program runs" [ $rc -eq 0 ]
check "the running old program was not disturbed" kill -0 "$pid"
check "told the user it is still running" has "$H" "it keeps running the old version"
check "new program in place" [ "$(h "$D/vaultis-gui")" = "$(h "$NEWDIR/vaultis/vaultis-gui")" ]
check "old program kept in previous/" [ "$(h "$D/previous/vaultis-gui")" = "$oldgui" ]
check "previous/version.txt names the old version" [ "$(cat "$D/previous/version.txt")" = "vaultis 0.7.9" ]
check "the old version file is in previous/ too" grep -qx "vaultis 0.7.9" "$D/previous/vaultis-version.txt"
check "no vault and no sample vault in previous/" cond '[ ! -e "$D/previous/sample-vault" ] && [ ! -e "$D/previous/myvault" ]'
check "the user's vault, prefs.json and notes.txt are byte-identical" [ "$(cd "$D" && sha256sum myvault/vault.pmv myvault/manifest/manifest.0 myvault/volume/vol.0 prefs.json notes.txt)" = "$before" ]
check "sample vault replaced, not merged" cond '[ ! -e "$D/sample-vault/practice-edit.txt" ] && cmp -s "$D/sample-vault/vault.pmv" "$NEWDIR/vaultis/sample-vault/vault.pmv"'
check "no temporary files left in the folder" [ -z "$(find "$D" -maxdepth 1 -name '.*incoming*')" ]
kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null

echo "== S3: the same release again: previous/ is replaced by the current files"
run "$H" "$NOSHIM" -- "" "$D"; check "exit 0" [ $? -eq 0 ]
check "previous/version.txt now names the version just replaced" [ "$(cat "$D/previous/version.txt")" = "$(cat "$NEWDIR/vaultis/vaultis-version.txt")" ]

echo "== S4: a previous/ holding something else is refused, and nothing changes"
echo keep > "$D/previous/mystuff.doc"; gui=$(h "$D/vaultis-gui")
run "$H" "$NOSHIM" -- "" "$D"; rc=$?
check "refused (non-zero exit)" [ $rc -ne 0 ]
check "says why" has "$H" "holds something this installer did not put there"
check "the user's file survives" [ -f "$D/previous/mystuff.doc" ]
check "the install is unchanged" [ "$(h "$D/vaultis-gui")" = "$gui" ]

echo "== S5: refusals"
refused() { # <name> <expected message> <installer args...>
  local name=$1 msg=$2; shift 2
  local H=$T/r-$name D=$T/r-$name/dest
  run "$H" "${SHIM:-$NOSHIM}" -- "$@"; local rc=$?
  if [ $rc -ne 0 ] && has "$H" "$msg" && [ -z "$(find "$H" -name vaultis-gui -print -quit)" ]; then ok "$name: refused, nothing installed"
  else bad "$name: rc=$rc, log: $(tr '\n' ' ' < "$H.log" | tail -c 300)"; fi
}
refused nosha "with no .sha256 beside it" v0.6.0-nosha "$T/r-nosha/dest"
refused badsha "does not match its published checksum" v0.6.1-badsha "$T/r-badsha/dest"
refused symlink "contains a symbolic link" v0.6.2-symlink "$T/r-symlink/dest"
refused layout "not laid out as a vaultis package" v0.6.3-layout "$T/r-layout/dest"
refused nolinux "has no Linux package" v0.6.4-nolinux "$T/r-nolinux/dest"
refused badtag "is not a vaultis release tag" v1 "$T/r-badtag/dest"
refused notag "no published release is tagged v9.9.9" v9.9.9 "$T/r-notag/dest"
mkdir -p "$T/r-vault/dest"; touch "$T/r-vault/dest/vault.pmv"
refused vault "looks like a vault" "" "$T/r-vault/dest"
check "vault folder: refused before contacting GitHub" [ ! -s "$FAKEROOT/curl.log" ]
mkdir -p "$T/r-file"; echo x > "$T/r-file/dest"
refused file "is a file, not a folder" "" "$T/r-file/dest"
mkdir -p "$T/r-dirclash/dest/vaultis/vaultis-version.txt"
H=$T/r-dirclash; run "$H" "$NOSHIM" -- "" "$H/dest"
check "a folder where the package puts a file: refused with a reason" has "$H" "is a folder where this package puts a file"
check "  ...and wrote nothing (checked before writing)" cond '[ -z "$(ls -A "$H/dest/vaultis" | grep -vx vaultis-version.txt)" ]'
SHIM=$T/shim-arm; mkdir -p "$SHIM"; printf '#!/bin/sh\ncase "$1" in -m) echo aarch64;; *) /usr/bin/uname "$@";; esac\n' > "$SHIM/uname"; chmod +x "$SHIM/uname"
refused arm "no vaultis package for aarch64 Linux" "" "$T/r-arm/dest"
SHIM=$T/shim-oldglibc; mkdir -p "$SHIM"; printf '#!/bin/sh\necho "glibc 2.31"\n' > "$SHIM/getconf"; chmod +x "$SHIM/getconf"
refused oldglibc "needs glibc 2.35 or newer; this system has 2.31" "" "$T/r-oldglibc/dest"
SHIM=$T/shim-musl; mkdir -p "$SHIM"; printf '#!/bin/sh\nexit 1\n' > "$SHIM/getconf"; chmod +x "$SHIM/getconf"
refused musl "needs glibc 2.35 or newer. Build" "" "$T/r-musl/dest"
SHIM=$T/shim-newglibc; mkdir -p "$SHIM"; printf '#!/bin/sh\necho "glibc 2.100"\n' > "$SHIM/getconf"; chmod +x "$SHIM/getconf"
H=$T/r-newglibc; run "$H" "$SHIM" -- "" "$H/dest"; check "glibc 2.100 compares as newer than 2.35 (installs)" [ -x "$H/dest/vaultis/vaultis-gui" ]
unset SHIM

echo "== S6: a symbolic link where the program goes is replaced, not written through"
H=$T/h6; D=$H/dest/vaultis; mkdir -p "$D"; echo "not yours" > "$H/elsewhere"; ln -s "$H/elsewhere" "$D/vaultis-gui"
run "$H" "$NOSHIM" -- "" "$H/dest"; check "exit 0" [ $? -eq 0 ]
check "the link is now the program" cond '[ -f "$D/vaultis-gui" ] && [ ! -L "$D/vaultis-gui" ]'
check "the file it pointed at is untouched" grep -qx "not yours" "$H/elsewhere"

echo "== S7: with a Desktop folder, the launchers are put on it too"
H=$T/h7; mkdir -p "$H/Desktop"; run "$H" "$NOSHIM" -- "" "$H/dest"
check "both launchers on the Desktop" cond '[ -x "$H/Desktop/vaultis.desktop" ] && [ -x "$H/Desktop/vaultis-edit.desktop" ]'

echo "== S8: the macOS path, on this machine with stand-ins for the Mac tools"
MS=$T/shim-mac; mkdir -p "$MS"
printf '#!/bin/sh\ncase "$1" in -m) echo arm64;; *) echo Darwin;; esac\n' > "$MS/uname"
printf '#!/bin/sh\n# plutil -extract CFBundleIdentifier raw -o - <plist>\nfor last; do :; done\ngrep -q dev.vaultis.vaultis "$last" && echo dev.vaultis.vaultis\n' > "$MS/plutil"
printf '#!/bin/sh\nif [ "$1" = -x ]; then mkdir -p "$4" && cd "$4" && unzip -q "$3"; else cp -R "$1" "$2"; fi\n' > "$MS/ditto"
printf '#!/bin/sh\nexit 0\n' > "$MS/codesign"
printf '#!/bin/sh\nshift 2\nexec sha256sum "$@"\n' > "$MS/shasum"
chmod +x "$MS"/*
MACSRC=$T/mac-src; mkdir -p "$MACSRC/vaultis.app/Contents/MacOS" "$MACSRC/vaultis.app/Contents/Resources"
printf '<plist><dict><key>CFBundleIdentifier</key><string>dev.vaultis.vaultis</string></dict></plist>\n' > "$MACSRC/vaultis.app/Contents/Info.plist"
echo app-v1 > "$MACSRC/vaultis.app/Contents/MacOS/vaultis-gui"
MZ=$PK/vaultis-v0.8.0-macos-universal.zip; rm -f "$MZ"; (cd "$MACSRC" && zip -qr "$MZ" vaultis.app); (cd "$PK" && sha256sum "${MZ##*/}" > "${MZ##*/}.sha256")
publish v0.8.0 yes "$PK/v0.8.0/vaultis-v0.8.0-linux-x86_64.tar.gz" "$PK/v0.8.0/vaultis-v0.8.0-linux-x86_64.tar.gz.sha256" "$MZ" "$MZ.sha256"
H=$T/h8; run "$H" "$MS" --; rc=$?
check "mac: fresh install exit 0" [ $rc -eq 0 ]
check "mac: vaultis.app in ~/Applications" [ -f "$H/Applications/vaultis.app/Contents/MacOS/vaultis-gui" ]
check "mac: downloaded the macOS package, not the Linux one" grep -q 'macos-universal.zip$' "$FAKEROOT/curl.log"
run "$H" "$MS" --; rc=$?
check "mac: upgrade exit 0" [ $rc -eq 0 ]
check "mac: replaced app kept under Application Support/previous" [ -f "$H/Library/Application Support/dev.vaultis.vaultis/previous/vaultis.app/Contents/MacOS/vaultis-gui" ]
mkdir -p "$T/m-vault"; touch "$T/m-vault/vault.pmv"
H=$T/h8b; run "$H" "$MS" -- "" "$T/m-vault"; rc=$?
check "mac: a vault folder is refused" cond '[ $rc -ne 0 ] && has "$H" "looks like a vault"'

echo "== S9: a folder the user keeps other things in gets a vaultis subfolder, nothing else"
H=$T/h9; mkdir -p "$H/stuff"; echo mine > "$H/stuff/a.txt"
run "$H" "$NOSHIM" -- "" "$H/stuff"; check "exit 0" [ $? -eq 0 ]
check "installed in stuff/vaultis" [ -x "$H/stuff/vaultis/vaultis-gui" ]
check "nothing else written into stuff/" [ "$(ls -A "$H/stuff" | sort | tr '\n' ' ')" = "a.txt vaultis " ]

echo "== S10: an install with a vault kept beside the program is upgraded in place, vault untouched"
H=$T/h10; run "$H" "$NOSHIM" -- "" "$H/apps"; D=$H/apps/vaultis
mkdir -p "$D/manifest" "$D/volume"; head -c 2048 /dev/urandom > "$D/vault.pmv"
head -c 300 /dev/urandom > "$D/manifest/manifest.0"; head -c 900 /dev/urandom > "$D/volume/vol.0"; echo '{}' > "$D/prefs.json"
before=$(cd "$D" && sha256sum vault.pmv manifest/manifest.0 volume/vol.0 prefs.json)
run "$H" "$NOSHIM" -- "" "$D"; rc=$?
check "exit 0" [ $rc -eq 0 ]
check "said it upgrades in place" has "$H" "already holds vaultis -- upgrading it in place"
check "no vaultis/vaultis subfolder was made" [ ! -e "$D/vaultis" ]
check "the vault beside the program is byte-identical" [ "$(cd "$D" && sha256sum vault.pmv manifest/manifest.0 volume/vol.0 prefs.json)" = "$before" ]

echo "== S11: a vaultis subfolder that is a vault is refused"
mkdir -p "$T/r-subvault/dest/vaultis"; touch "$T/r-subvault/dest/vaultis/vault.pmv"
refused subvault "looks like a vault" "" "$T/r-subvault/dest"
check "  ...and the vault folder holds only its vault.pmv" [ "$(ls -A "$T/r-subvault/dest/vaultis")" = vault.pmv ]

echo
echo "RESULT: $pass passed, $fail failed"
[ $fail -eq 0 ]

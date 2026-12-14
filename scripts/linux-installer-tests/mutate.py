"""Write one copy of get_vaultis.bat per safety check, with that check switched off:
mutate.py <get_vaultis.bat> <out dir>. Prints the copies' names. run.sh must fail on every
one of them; mutants.sh runs it on each. An entry that no longer matches the installer's
text stops this script with its name: update the entry with the check it describes."""
import os
import sys

bat, out = sys.argv[1], sys.argv[2]
src = open(bat, "rb").read().decode("ascii")

# name: (old, new, which occurrence to replace, 1-based)
MUTATIONS = {
    "checksum-not-compared": ('if [ "$EXPECTED" != "$ACTUAL" ]; then', "if false; then", 1),
    "sha256-not-required": ('grep -qxF "$PKG_URL.sha256" <<< "$URLS" ||', "true ||", 1),
    "vault-folder-allowed": ('elif looks_like_vault "$CHOSEN"; then', "elif false; then", 1),
    "no-vaultis-subfolder": ('DEST_DIR="${CHOSEN%/}/vaultis"', 'DEST_DIR="$CHOSEN"', 1),
    "vault-subfolder-allowed": (
        'if [ -d "$DEST_DIR" ] && ! is_vaultis_install "$DEST_DIR" && looks_like_vault "$DEST_DIR"; then',
        "if false; then",
        1,
    ),
    "written-over-not-renamed": (
        'cp -p "$item" "$DEST/.$name.incoming-$$" || die "could not write $name into $DEST."\r\n'
        '        mv -fT "$DEST/.$name.incoming-$$" "$target" || die "could not put $name in place in $DEST."',
        'cp -p "$item" "$target" || die "could not write $name into $DEST."',
        1,
    ),
    "symlink-allowed": ('if [ -n "$(find "$NEW" -type l -print -quit)" ]; then', "if false; then", 1),
    "sample-vault-merged": (
        '                rm -rf "$target"\r\n                if [ -e "$target" ] || [ -L "$target" ]; then',
        '                true\r\n                if false; then',
        1,
    ),
    "foreign-previous-deleted": (
        'if is_vaultis_install "$DEST" && { [ -e "$PREV" ] || [ -L "$PREV" ]; } && ! is_previous_copy "$PREV"; then',
        "if false; then",
        1,
    ),
    "no-preflight-for-folder-clash": ('    elif [ -d "$target" ] && [ ! -L "$target" ]; then', "    elif false; then", 1),
    "glibc-floor-ignored": ('MIN_GLIBC="2.35"', 'MIN_GLIBC="2.0"', 1),
    "arch-not-checked": ('if [ "$(uname -m)" != x86_64 ]; then', "if false; then", 1),
}

for name, (old, new, nth) in MUTATIONS.items():
    count = src.count(old)
    assert count >= nth, f"{name}: found {count} occurrence(s), need #{nth}"
    i = -1
    for _ in range(nth):
        i = src.index(old, i + 1)
    mutated = src[:i] + new + src[i + len(old):]
    os.makedirs(f"{out}/{name}", exist_ok=True)
    open(f"{out}/{name}/get_vaultis.bat", "wb").write(mutated.encode("ascii"))
    print(name)

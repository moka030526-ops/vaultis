#!/usr/bin/env bash
# The upgrade rule between two releases, with real builds of both: the safety copy on the
# way up, the newer-vault refusal on the way back, and that the old release still reads
# everything the new one writes. run.sh builds the probes and calls this:
#   checks.sh OLD_PROBE NEW_PROBE OLD_VERSION NEW_VERSION WORK_DIR
# Single-quoted checks are deliberate: cond() and the stand-in tools expand them when they
# run, not when they are written.
# shellcheck disable=SC2016
set -u
OLD=$1; NEW=$2; OV=$3; NV=$4; W=$5
V=$W/vaults/household
BK=$W/vaults/vaultis-backups
rm -rf "$W"; mkdir -p "$W/vaults"
pass=0; fail=0
ok()  { echo "  PASS  $1"; pass=$((pass + 1)); }
bad() { echo "  FAIL  $1"; fail=$((fail + 1)); }
check() { local d=$1; shift; if "$@"; then ok "$d"; else bad "$d"; fi; }
cond() { eval "$1"; }
# Every file of a vault folder with its hash; $2 names one file to leave out.
sums() { (cd "$1" && find . -type f ! -name "${2:-/}" -print0 | sort -z | xargs -0 sha256sum); }
# Only the vault's data: what a safety copy (and Backup) copies -- vault.pmv, manifest/, volume/.
data_sums() { (cd "$1" && find . -type f \( -name vault.pmv -o -path './manifest/*' -o -path './volume/*' \) -print0 | sort -z | xargs -0 sha256sum); }
# Both builds dump the vault (a read-only open) and the dumps must be byte-identical.
same_dumps() {
    "$OLD" dump "$1" > "$W/d.old" 2> "$W/d.old.err" || { echo "    $OV could not read it: $(tail -1 "$W/d.old.err")"; return 1; }
    "$NEW" dump "$1" > "$W/d.new" 2> "$W/d.new.err" || { echo "    $NV could not read it: $(tail -1 "$W/d.new.err")"; return 1; }
    cmp -s "$W/d.old" "$W/d.new" || { diff "$W/d.old" "$W/d.new" | head -8 | sed 's/^/    /'; return 1; }
}
written_by() { "$NEW" dump "$1" | grep -o '"written_by": *"[^"]*"' | sed 's/.*"\([^"]*\)"$/\1/'; }
copies() { find "$BK" -mindepth 1 -maxdepth 1 -type d -name 'household@*' 2>/dev/null | wc -l; }

echo "== 1. $OV makes a vault"
"$OLD" create "$V" > /dev/null; check "$OV created it" [ $? -eq 0 ]
check "it is stamped $OV" [ "$(written_by "$V")" = "$OV" ]
check "both builds read it identically" same_dumps "$V"
sums "$V" > "$W/before.sums"; data_sums "$V" > "$W/before.data.sums"; cp "$W/d.old" "$W/before.dump"; cp "$V.ids" "$W/before.ids"

echo "== 2. $NV opens it read-only: no safety copy, nothing written"
"$NEW" dump "$V" > /dev/null
check "no vaultis-backups folder after a read-only open" [ ! -e "$BK" ]
check "the vault's files are unchanged" cond '[ "$(sums "$V" vaultis.lock)" = "$(grep -v " ./vaultis.lock$" "$W/before.sums")" ]'

echo "== 3. $NV opens it for editing: a verified safety copy first"
"$NEW" modify "$V" new1 > /dev/null; check "$NV edited it" [ $? -eq 0 ]
check "exactly one safety copy" [ "$(copies)" -eq 1 ]
COPY=$(find "$BK" -mindepth 1 -maxdepth 1 -type d -name 'household@*' | head -1)
echo "    copy: ${COPY#"$W/"}"
check "it is named after the vault and the version that last saved it" cond '[[ "${COPY##*/}" == "household@v$OV@"* ]] && [[ "${COPY##*/}" =~ @[0-9]{8}-[0-9]{6}$ ]]'
check "it is marked complete" [ -f "$COPY/SAFETY-COPY-COMPLETE" ]
check "it holds exactly vault.pmv, manifest/, volume/ and its completion marker" cond '[ "$(cd "$COPY" && ls -A | LC_ALL=C sort | tr "\n" " ")" = "SAFETY-COPY-COMPLETE manifest vault.pmv volume " ]'
check "its vault files are the $OV vault's, byte for byte" cond '[ "$(data_sums "$COPY")" = "$(cat "$W/before.data.sums")" ]'
check "  (control: that comparison sees all $(wc -l < "$W/before.data.sums") data files)" [ "$(wc -l < "$W/before.data.sums")" -ge 3 ]
cp "$W/before.ids" "$COPY.ids"
"$OLD" dump "$COPY" > "$W/copy.dump" 2>&1
check "$OV opens the copy, and it holds exactly the vault as $OV left it" cmp -s "$W/copy.dump" "$W/before.dump"
check "the vault is now stamped $NV" [ "$(written_by "$V")" = "$NV" ]
check "$OV reads what $NV wrote, identically" same_dumps "$V"
check "control: the edit changed the dump" cond '! cmp -s "$W/before.dump" "$W/d.new"'

echo "== 4. $NV edits it again: no second copy"
"$NEW" modify "$V" new2 > /dev/null; check "$NV edited it again" [ $? -eq 0 ]
check "still exactly one safety copy" [ "$(copies)" -eq 1 ]

echo "== 5. $NV compacts it; $OV still reads it"
"$NEW" compact-volume "$V" > /dev/null; check "$NV compacted the volume" [ $? -eq 0 ]
check "$OV reads it identically" same_dumps "$V"
"$NEW" compact-history "$V" > /dev/null; check "$NV trimmed the history" [ $? -eq 0 ]
check "$OV reads it identically" same_dumps "$V"

echo "== 6. $OV tries to edit the vault $NV saved: refused, nothing changed"
sums "$V" vaultis.lock > "$W/pre-old.sums"
"$OLD" modify "$V" old1 > "$W/old-modify.out" 2>&1; rc=$?
check "$OV's edit is refused" [ $rc -ne 0 ]
check "  ...because the vault is newer (NewerVault, written_by $NV)" grep -qF "NewerVault { written_by: \"$NV\" }" "$W/old-modify.out"
"$OLD" compact-volume "$V" > "$W/old-compact.out" 2>&1; rc=$?
check "$OV's compaction is refused the same way" cond '[ $rc -ne 0 ] && grep -q NewerVault "$W/old-compact.out"'
check "the vault's files are unchanged by both attempts" cond '[ "$(sums "$V" vaultis.lock)" = "$(cat "$W/pre-old.sums")" ]'
check "$OV still reads it, identically" same_dumps "$V"
check "no further safety copy" [ "$(copies)" -eq 1 ]

echo "== 7. A vault $NV makes from scratch"
F=$W/vaults/fresh
"$NEW" create "$F" > /dev/null; check "$NV created it" [ $? -eq 0 ]
check "stamped $NV" [ "$(written_by "$F")" = "$NV" ]
check "$OV reads it identically" same_dumps "$F"
"$OLD" modify "$F" old1 > "$W/old-fresh.out" 2>&1; rc=$?
check "$OV cannot edit it (NewerVault)" cond '[ $rc -ne 0 ] && grep -q NewerVault "$W/old-fresh.out"'

echo "== 8. Controls"
check "$OV refuses a wrong password" "$OLD" badpw "$V"
check "$NV refuses a wrong password" "$NEW" badpw "$V"
check "the two probes are different builds" cond '! cmp -s "$OLD" "$NEW"'

echo
echo "header prefix: $(grep -h '^header-prefix' "$W/d.new")"
echo "RESULT: $pass passed, $fail failed"
[ "$fail" -eq 0 ]

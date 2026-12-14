#!/usr/bin/env bash
#
# Switches off each of get_vaultis.bat's Linux safety checks in turn (mutate.py) and runs
# run.sh against every copy. Each copy must fail at least one check; one that passes is a
# guard the tests do not cover.
#
#   scripts/linux-installer-tests/mutants.sh PACKAGE [WORK_DIR]
set -uo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
PKG=$(realpath "${1:?usage: mutants.sh PACKAGE [WORK_DIR]}")
W=${2:-$(mktemp -d)}
rm -rf "$W"; mkdir -p "$W"
python3 -I "$here/mutate.py" "$here/../../get_vaultis.bat" "$W/mutants" > "$W/names" || exit 2
missed=0
while read -r name; do
  out=$(INSTALLER="$W/mutants/$name/get_vaultis.bat" bash "$here/run.sh" "$PKG" "$W/run-$name" 2>&1)
  fails=$(grep -c '  FAIL ' <<< "$out")
  if [ "$fails" -gt 0 ]; then
    echo "caught  $name ($fails failing check(s), first: $(grep -m1 '  FAIL ' <<< "$out" | sed 's/^ *FAIL *//' | cut -c1-70))"
  else
    echo "MISSED  $name"; missed=$((missed + 1))
  fi
  rm -rf "$W/run-$name"
done < "$W/names"
echo "RESULT: $(wc -l < "$W/names") checks switched off, $missed missed"
[ "$missed" -eq 0 ]

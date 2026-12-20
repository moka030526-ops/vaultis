#!/usr/bin/env bash
#
# Run the test configurations CI runs, with one command:
#
#   scripts/test.sh                 all of them
#   scripts/test.sh default fault   only the named ones
#   CLEAN=1 scripts/test.sh         build from scratch, in a directory deleted afterwards
#
#   clippy    cargo clippy on everything, warnings denied
#   mobile    vaultis-core without default features, and vaultis-ffi: what the phone and
#             the static musl binary ship (a `-p` build does not unify features)
#   fault     crash and full-disk recovery, through the real fault points
#   default   the whole workspace, default features
#   release   the suite in the release profile (overflow checks on, stripped)
#
# Nearly all the time is compiling, so the configurations share the ordinary target/
# directory: a library they build alike is built once, and a run compiles only what
# changed since the last build. Those of the dev profile run one after another (a build
# with other features replaces the program another's tests launch), beside the release one.
#
# How much runs at once follows the machine, as in domus-pms's test runner: one compiler a
# core, fewer when the memory free now would not hold them. Both builds draw from that one
# pool, so cores one of them leaves idle go to the other.
#
# Logs: target/matrix/<name>.log. Needs cargo-nextest
# (`cargo install --locked cargo-nextest`). Exits 1 if any configuration failed.
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

declare -A CMD=(
    [clippy]="cargo clippy --workspace --all-targets --all-features -- -D warnings"
    [mobile]="cargo nextest run --no-fail-fast -p vaultis-core --no-default-features && cargo nextest run --no-fail-fast -p vaultis-ffi"
    [fault]="cargo nextest run --no-fail-fast -p vaultis-core -p vaultis --features vaultis/fault-injection"
    [default]="cargo nextest run --no-fail-fast --workspace --all-targets"
    [release]="cargo nextest run --no-fail-fast --workspace --release"
)
ALL=(clippy mobile fault default release)  # `default` ends the dev ones, so target/ is left with the normal program

names=("$@")
[[ ${#names[@]} -gt 0 ]] || names=("${ALL[@]}")
dev=() release=()
for n in "${names[@]}"; do
    [[ -n "${CMD[$n]:-}" ]] || { echo "unknown configuration '$n' (one of: ${ALL[*]})" >&2; exit 2; }
    if [[ "$n" == release ]]; then release=(release); else dev+=("$n"); fi
done
command -v cargo-nextest >/dev/null ||
    { echo "cargo-nextest is not installed: cargo install --locked cargo-nextest" >&2; exit 2; }

out=target/matrix
mkdir -p "$out"
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp" ${CLEAN:+"$out/build"}' EXIT
[[ -z "${CLEAN:-}" ]] || { rm -rf -- "$out/build"; export CARGO_TARGET_DIR="$PWD/$out/build"; }

# One compiler a core, and half a GB of the free memory each (measured: a quarter) after
# 3 GB for everything else.
cores=$(nproc) jobs=$(nproc)
free=$(awk '/^MemAvailable:/ {print int($2 / 1048576)}' /proc/meminfo 2>/dev/null)
(( (${free:-999} - 3) * 2 >= jobs )) || jobs=$(( (free - 3) * 2 ))
(( jobs >= 2 )) || jobs=2
# The pool, in the form cargo and rustc take from make: a pipe holding one byte for each
# compiler that may start. Each lane's cargo may always run one without a byte.
mkfifo "$tmp/jobs"
exec 9<>"$tmp/jobs"
(( jobs == 2 )) || printf '%*s' $(( jobs - 2 )) '' >&9
export MAKEFLAGS="-j$jobs --jobserver-auth=fifo:$tmp/jobs"

run() {
    local n=$1 t0=$SECONDS result=ok detail
    bash -c "${CMD[$n]}" > "$out/$n.log" 2>&1 || { result=FAILED; touch "$tmp/failed"; }
    # nextest's summary line(s), or the last line of a failed build or lint.
    detail=$(grep -hE '^ +Summary ' "$out/$n.log" | sed -E 's/^ +Summary +//' | paste -sd ';' -)
    [[ -n "$detail" ]] || detail=$(grep -v '^\s*$' "$out/$n.log" | tail -n 1)
    printf '%-8s %-6s %5ss  %s\n' "$n" "$result" $(( SECONDS - t0 )) "$detail"
    [[ "$result" == ok ]] || grep -hE '^ +(FAIL|TIMEOUT|SIG[A-Z]+) ' "$out/$n.log" | sort -u
}
lane() { local n; for n in "$@"; do run "$n"; done; }

echo "==> ${names[*]}: up to $jobs compilers at once ($cores cores, ${free:-?} GB free; logs in $out/)"
set -m  # each lane in a process group of its own, so that stopping the run stops its compilers
lanes=()
trap 'for p in "${lanes[@]}"; do kill -- "-$p" 2>/dev/null; done; wait; exit 130' INT TERM HUP
lane ${dev[@]+"${dev[@]}"} & lanes+=($!)
lane ${release[@]+"${release[@]}"} & lanes+=($!)
wait
echo "==> $SECONDS s; the builds take $(du -sh "${CARGO_TARGET_DIR:-target}" | cut -f1)$([[ -n "${CLEAN:-}" ]] || echo " (cargo clean deletes them)")"
[[ ! -e "$tmp/failed" ]]

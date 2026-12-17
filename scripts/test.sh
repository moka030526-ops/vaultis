#!/usr/bin/env bash
#
# Run the test configurations CI runs, side by side, with one command:
#
#   scripts/test.sh                 all of them
#   scripts/test.sh default fault   only the named ones
#
#   clippy    cargo clippy on everything, warnings denied
#   default   the whole workspace, default features
#   mobile    vaultis-core without default features, and vaultis-ffi: what the phone and
#             the static musl binary ship (a `-p` build does not unify features)
#   fault     crash and full-disk recovery, through the real fault points
#   release   the suite in the release profile (overflow checks on, stripped)
#
# Each configuration builds in its own target directory under target/matrix/, so they
# can run at once: in a shared one, a build with other features would replace the
# `vaultis` binary the crash tests launch while they run. Each directory is deleted when
# its configuration ends (together they take tens of gigabytes), so a run builds from
# scratch; KEEP_BUILDS=1 keeps them, and the next run builds only what changed. The logs
# stay. The CPU cores are split
# between the configurations, so a run never starts more compilers than one build
# would. Logs: target/matrix/<name>.log. Needs cargo-nextest
# (`cargo install --locked cargo-nextest`). Exits 1 if any configuration failed.
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

declare -A CMD=(
    [clippy]="cargo clippy --workspace --all-targets --all-features -- -D warnings"
    [default]="cargo nextest run --workspace --all-targets"
    [mobile]="cargo nextest run -p vaultis-core --no-default-features && cargo nextest run -p vaultis-ffi"
    [fault]="cargo nextest run -p vaultis-core -p vaultis --features vaultis/fault-injection"
    [release]="cargo nextest run --workspace --release"
)
ALL=(clippy default mobile fault release)

names=("$@")
[[ ${#names[@]} -gt 0 ]] || names=("${ALL[@]}")
for n in "${names[@]}"; do
    [[ -n "${CMD[$n]:-}" ]] || { echo "unknown configuration '$n' (one of: ${ALL[*]})" >&2; exit 2; }
done
command -v cargo-nextest >/dev/null ||
    { echo "cargo-nextest is not installed: cargo install --locked cargo-nextest" >&2; exit 2; }

jobs=$(( $(nproc) / ${#names[@]} ))
(( jobs >= 2 )) || jobs=2
out=target/matrix
mkdir -p "$out"

run() {
    local n=$1 t0=$SECONDS rc
    CARGO_TARGET_DIR="$PWD/$out/$n" CARGO_BUILD_JOBS=$jobs bash -c "${CMD[$n]}" > "$out/$n.log" 2>&1
    rc=$?
    echo "$rc $(( SECONDS - t0 ))" > "$out/$n.status"
    [[ -n "${KEEP_BUILDS:-}" ]] || rm -rf -- "${out:?}/${n:?}"
}

echo "==> ${names[*]} (in parallel, $jobs build jobs each; logs in $out/)"
rm -f "$out"/*.status
for n in "${names[@]}"; do run "$n" & done
wait

failed=0
for n in "${names[@]}"; do
    read -r rc secs < "$out/$n.status"
    result=ok
    if [[ "$rc" != 0 ]]; then result=FAILED; failed=1; fi
    # nextest's summary line(s), or the last line of a failed build or lint.
    detail=$(grep -hE '^ +Summary ' "$out/$n.log" | sed -E 's/^ +Summary +//' | paste -sd ';' -)
    [[ -n "$detail" ]] || detail=$(grep -v '^\s*$' "$out/$n.log" | tail -n 1)
    printf '%-8s %-6s %5ss  %s\n' "$n" "$result" "$secs" "$detail"
done
exit "$failed"

#!/usr/bin/env bash
#
# Checks the upgrade rule between the previous release and this one, with real builds of
# both. compat_probe.rs is compiled as a vaultis-core example in a git worktree of each,
# then checks.sh hands one vault back and forth between the two builds.
#
#   scripts/release-compat/run.sh OLD_REF [NEW_REF] [WORK_DIR]
#
#   OLD_REF   the previous release's tag, e.g. v0.7.0
#   NEW_REF   what is being released; defaults to HEAD. Its version must differ from
#             OLD_REF's, so run this after the release commit's version bump.
#   WORK_DIR  worktrees, builds and vaults; defaults to a new temporary folder.
set -uo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/../.." && pwd)
OLD_REF=${1:?usage: run.sh OLD_REF [NEW_REF] [WORK_DIR]}
NEW_REF=${2:-HEAD}
W=${3:-$(mktemp -d)}
mkdir -p "$W" && W=$(cd "$W" && pwd)

version_at() {
  git -C "$repo" show "$1:crates/vaultis-core/Cargo.toml" | sed -n 's/^version = "\(.*\)"$/\1/p' | head -n 1
}
OV=$(version_at "$OLD_REF"); NV=$(version_at "$NEW_REF")
[ -n "$OV" ] && [ -n "$NV" ] || { echo "could not read the version at $OLD_REF or $NEW_REF"; exit 2; }
[ "$OV" != "$NV" ] || { echo "$OLD_REF and $NEW_REF are both version $OV: bump the version first"; exit 2; }

cleanup() { for s in old new; do git -C "$repo" worktree remove --force "$W/wt-$s" 2> /dev/null; done; }
trap cleanup EXIT
build() { # <old|new> <ref>
  git -C "$repo" worktree add --detach "$W/wt-$1" "$2" > /dev/null 2>&1 || { echo "cannot check out $2"; exit 2; }
  mkdir -p "$W/wt-$1/crates/vaultis-core/examples"
  cp "$here/compat_probe.rs" "$W/wt-$1/crates/vaultis-core/examples/compat_probe.rs"
  (cd "$W/wt-$1" && CARGO_TARGET_DIR="$W/target-$1" \
    cargo build --release --locked -q -p vaultis-core --example compat_probe) ||
    { echo "the probe does not build at $2"; exit 2; }
}
echo "building the probe at $OLD_REF ($OV) and at $NEW_REF ($NV)"
build old "$OLD_REF"
build new "$NEW_REF"
bash "$here/checks.sh" "$W/target-old/release/examples/compat_probe" \
  "$W/target-new/release/examples/compat_probe" "$OV" "$NV" "$W/run"

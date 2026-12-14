# Release compatibility check

Before a release, check that it keeps the upgrade rule with the release before it, using
real builds of both:

```bash
scripts/release-compat/run.sh v0.7.0      # the previous release's tag; HEAD is the new one
```

Run it after the release commit's version bump: the two versions must differ, or the rule
has nothing to act on. `run.sh` checks out both versions in git worktrees, compiles
`compat_probe.rs` as a `vaultis-core` example in each, and runs `checks.sh` (35 checks):

* the new version opens an old vault read-only without copying or writing anything;
* its first writable open makes exactly one safety copy, named after the old version,
  marked complete, holding the vault's data files byte for byte, which the old version
  opens and reads unchanged;
* a second edit makes no second copy;
* the old version reads everything the new one writes, compaction included, identically;
* the old version's edit and compaction of a vault the new one saved are refused with
  `NewerVault`, and change nothing;
* the same for a vault the new version creates;
* controls: wrong passwords are refused, an edit changes the dump, the two builds differ.

The probe is not part of the workspace, so nothing builds it but this script. It has to
compile against both versions: when the core's API changes, it may need an edit.

//! The app's own command line: `vaultis-gui [DIR] [--write]`, plus `--help`, `--version`,
//! and the refusal of the removed `--tui` flag. These spawn the real binary and pin its
//! output and exit codes. They need no display: every case returns before a window opens.

use std::process::Command;

fn app() -> &'static str {
    env!("CARGO_BIN_EXE_vaultis-gui")
}

/// The terminal UI was removed. Its old flag must fail loudly with a pointer to the app,
/// wherever it appears on the line, and never be taken as a vault directory name.
#[test]
fn the_removed_tui_flag_is_refused_with_a_pointer_to_the_app() {
    for args in [&["--tui"][..], &["--tui", "/some/dir"], &["/some/dir", "--write", "--tui"]] {
        let out = Command::new(app()).args(args).output().expect("run --tui");
        assert!(!out.status.success(), "{args:?} must exit non-zero");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("terminal UI (--tui) has been removed"), "{args:?}: {stderr}");
        assert!(stderr.contains("vaultis-gui [DIR]"), "{args:?}: {stderr}");
    }
}

/// `--version` and `--help` are answered, never resolved as a vault directory. Audit
/// 2026-07-29 round 2, L-1: `vaultis-gui --version` used to open `--version/vault.pmv` —
/// silently on Windows, where the GUI subsystem gives the error message nowhere to go.
#[test]
fn version_and_help_are_answered_without_opening_a_vault() {
    for flag in ["--version", "-V"] {
        let out = Command::new(app()).arg(flag).output().expect("run --version");
        assert!(out.status.success(), "{flag} must exit 0");
        // Exactly one line: what a bug report gets pasted from, and what
        // scripts/publish_vaultis.sh's tag/crate-version check makes meaningful.
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            concat!("vaultis ", env!("CARGO_PKG_VERSION")),
            "{flag} should print name + version alone"
        );
    }
    for flag in ["--help", "-h"] {
        let out = Command::new(app()).arg(flag).output().expect("run --help");
        assert!(out.status.success(), "{flag} must exit 0");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.starts_with(concat!("vaultis ", env!("CARGO_PKG_VERSION"), " —")),
            "help's first line should be the version line; got: {stdout}"
        );
        assert!(stdout.contains("USAGE:") && stdout.contains("vaultis-gui --write [DIR]"), "got: {stdout}");
        // There is no console program any more: the help must not send anyone to one,
        // and must not offer the removed terminal UI.
        assert!(!stdout.contains("vaultis --help") && !stdout.contains("subcommand"), "got: {stdout}");
        assert!(!stdout.contains("--tui"), "help must not offer --tui");
    }
}

/// More than one vault DIR is a usage error, reported before any window opens, rather
/// than a silent open of the first with the rest ignored.
#[test]
fn a_second_vault_dir_is_a_usage_error() {
    let out = Command::new(app()).args(["some-vault-dir", "stray-extra-arg"]).output().expect("run");
    assert!(!out.status.success(), "an extra positional must exit non-zero");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("too many arguments") && stderr.contains("Usage: vaultis-gui"), "got: {stderr}");
}

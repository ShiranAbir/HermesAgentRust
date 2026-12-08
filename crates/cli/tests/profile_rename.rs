use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

fn cli(state: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hermes"))
        .arg("--state-dir")
        .arg(state)
        .args(arguments)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn profile(state: &Path, name: &str) -> PathBuf {
    state.join("profiles").join(name)
}

#[test]
fn rename_moves_the_directory_and_keeps_the_active_marker() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    assert!(
        cli(&state, &["profile", "create", "alpha"])
            .status
            .success()
    );
    assert!(cli(&state, &["profile", "use", "alpha"]).status.success());

    let renamed = cli(&state, &["profile", "rename", "alpha", "beta"]);
    assert!(
        renamed.status.success(),
        "{}",
        String::from_utf8_lossy(&renamed.stderr)
    );
    let text = stdout(&renamed);
    assert!(
        text.contains("Renamed profile 'alpha' to 'beta'."),
        "{text}"
    );
    assert!(profile(&state, "beta").is_dir());
    assert!(!profile(&state, "alpha").exists());
    let listed = stdout(&cli(&state, &["profile", "list"]));
    assert!(listed.contains("◆ beta"), "{listed}");
    assert!(!listed.contains("alpha"), "{listed}");
}

#[test]
fn rename_refuses_default_missing_and_existing_targets() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    assert!(
        cli(&state, &["profile", "create", "alpha"])
            .status
            .success()
    );
    assert!(cli(&state, &["profile", "create", "beta"]).status.success());

    let default = cli(&state, &["profile", "rename", "default", "Default Bot"]);
    assert!(
        default.status.success(),
        "{}",
        String::from_utf8_lossy(&default.stderr)
    );
    assert!(
        stdout(&default)
            .contains("\u{2713} Display name set: Default Bot (canonical id remains 'default')"),
        "{}",
        stdout(&default)
    );
    let listed = stdout(&cli(&state, &["profile", "list"]));
    assert!(listed.contains("Default Bot (default)"), "{listed}");
    assert!(!state.join("profiles/default").exists());

    let empty = cli(&state, &["profile", "rename", "default", "   "]);
    assert!(!empty.status.success());
    assert!(
        String::from_utf8_lossy(&empty.stderr).contains("Display name cannot be empty"),
        "{}",
        String::from_utf8_lossy(&empty.stderr)
    );

    let existing = cli(&state, &["profile", "rename", "alpha", "beta"]);
    assert!(!existing.status.success());
    assert!(String::from_utf8_lossy(&existing.stderr).contains("already exists"));

    let missing = cli(&state, &["profile", "rename", "nope", "other"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("unavailable"));
}

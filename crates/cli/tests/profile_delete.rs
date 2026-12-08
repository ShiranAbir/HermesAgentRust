use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use tempfile::TempDir;

fn cli(state: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hermes"))
        .arg("--state-dir")
        .arg(state)
        .args(arguments)
        .output()
        .unwrap()
}

fn cli_with_stdin(state: &Path, arguments: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_hermes"))
        .arg("--state-dir")
        .arg(state)
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn profile(state: &Path, name: &str) -> PathBuf {
    state.join("profiles").join(name)
}

#[test]
fn delete_removes_a_profile_after_confirmation() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let created = cli(&state, &["profile", "create", "alpha"]);
    assert!(created.status.success());
    assert!(profile(&state, "alpha").is_dir());

    let refused = cli_with_stdin(&state, &["profile", "delete", "alpha"], "no\n");
    assert!(refused.status.success());
    assert!(stdout(&refused).contains("Aborted."));
    assert!(profile(&state, "alpha").is_dir());

    let deleted = cli(&state, &["profile", "delete", "alpha", "--yes"]);
    assert!(
        deleted.status.success(),
        "{}",
        String::from_utf8_lossy(&deleted.stderr)
    );
    assert!(stdout(&deleted).contains("Deleted profile 'alpha'."));
    assert!(!profile(&state, "alpha").exists());
    let listed = stdout(&cli(&state, &["profile", "list"]));
    assert!(!listed.contains("alpha"), "{listed}");
}

#[test]
fn deleting_the_active_profile_falls_back_to_default() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    assert!(
        cli(&state, &["profile", "create", "alpha"])
            .status
            .success()
    );
    assert!(cli(&state, &["profile", "use", "alpha"]).status.success());
    let listed = stdout(&cli(&state, &["profile", "list"]));
    assert!(listed.contains("◆ alpha"), "{listed}");

    let deleted = cli(&state, &["profile", "delete", "alpha", "--yes"]);
    assert!(deleted.status.success());
    let listed = stdout(&cli(&state, &["profile", "list"]));
    assert!(listed.contains("◆ default"), "{listed}");
    assert!(!listed.contains("alpha"), "{listed}");
}

#[test]
fn default_and_missing_profiles_are_refused() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let default = cli(&state, &["profile", "delete", "default", "--yes"]);
    assert!(!default.status.success());
    assert!(String::from_utf8_lossy(&default.stderr).contains("built-in profile"));

    let missing = cli(&state, &["profile", "delete", "nope", "--yes"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("unavailable"));
}

#[test]
fn delete_requires_typing_the_profile_name() {
    let temp = TempDir::new().unwrap();
    let state = temp.path().join("home");
    assert!(
        cli(&state, &["profile", "create", "alpha"])
            .status
            .success()
    );
    let profile = profile(&state, "alpha");
    let refused = cli_with_stdin(&state, &["profile", "delete", "alpha"], "wrong\n");
    assert!(refused.status.success());
    assert!(profile.is_dir());
    let deleted = cli_with_stdin(&state, &["profile", "delete", "alpha"], "alpha\n");
    assert!(deleted.status.success(), "{}", stdout(&deleted));
    assert!(!profile.is_dir());
}

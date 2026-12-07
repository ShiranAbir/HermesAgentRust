use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use tempfile::TempDir;

fn cli(state: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hermes"))
        .arg("--state-dir")
        .arg(state)
        .arg("--profile")
        .arg("coder")
        .args(arguments)
        .output()
        .unwrap()
}

fn cli_with_stdin(state: &Path, arguments: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_hermes"))
        .arg("--state-dir")
        .arg(state)
        .arg("--profile")
        .arg("coder")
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

fn seed(state: &Path, config: &str) -> PathBuf {
    let profile = state.join("profiles").join("coder");
    std::fs::create_dir_all(profile.join("memories")).unwrap();
    std::fs::write(profile.join("config.yaml"), config).unwrap();
    profile
}

#[test]
fn status_reports_built_in_settings_and_provider() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    seed(
        &state,
        "memory:\n  provider: honcho\n  memory_enabled: true\n  user_profile_enabled: false\n",
    );
    let output = cli(&state, &["memory", "status"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = stdout(&output);
    assert!(text.contains("Memory injection:   enabled ✓"), "{text}");
    assert!(text.contains("User profile:       disabled ✗"), "{text}");
    assert!(text.contains("Memory tool:        enabled ✓"), "{text}");
    assert!(text.contains("Provider:  honcho"), "{text}");

    let disabled = cli(&state, &["memory", "status"]);
    assert!(disabled.status.success());
    let profile = state.join("profiles/coder");
    std::fs::write(
        profile.join("config.yaml"),
        "memory:\n  memory_enabled: false\n  user_profile_enabled: false\n",
    )
    .unwrap();
    let text = stdout(&cli(&state, &["memory", "status"]));
    assert!(text.contains("Memory tool:        disabled ✗"), "{text}");
    assert!(text.contains("Provider:  (none — built-in only)"), "{text}");
}

#[test]
fn off_clears_the_provider_and_keeps_comments() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(
        &state,
        "# keep this comment\nmemory:\n  provider: honcho\n  memory_enabled: true\n",
    );
    let output = cli(&state, &["memory", "off"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(stdout(&output).contains("Memory provider: built-in only"));
    let config = std::fs::read_to_string(profile.join("config.yaml")).unwrap();
    assert!(config.contains("# keep this comment"), "{config}");
    assert!(config.contains("provider: \"\""), "{config}");
    assert!(!config.contains("honcho"), "{config}");
}

#[test]
fn reset_deletes_selected_files_after_confirmation() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state, "memory:\n  provider: honcho\n");
    std::fs::write(profile.join("memories/MEMORY.md"), "note\n").unwrap();
    std::fs::write(profile.join("memories/USER.md"), "user\n").unwrap();

    let cancelled = cli_with_stdin(&state, &["memory", "reset"], "no\n");
    assert!(cancelled.status.success());
    assert!(stdout(&cancelled).contains("Cancelled."));
    assert!(profile.join("memories/MEMORY.md").exists());

    let user_only = cli(&state, &["memory", "reset", "--yes", "--target", "user"]);
    assert!(
        user_only.status.success(),
        "{}",
        String::from_utf8_lossy(&user_only.stderr)
    );
    assert!(stdout(&user_only).contains("Deleted USER.md"));
    assert!(!profile.join("memories/USER.md").exists());
    assert!(profile.join("memories/MEMORY.md").exists());

    let all = cli(&state, &["memory", "reset", "--yes"]);
    assert!(all.status.success());
    assert!(stdout(&all).contains("Deleted MEMORY.md"));
    assert!(!profile.join("memories/MEMORY.md").exists());
}

#[test]
fn reset_reports_nothing_to_do_when_files_are_absent() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    seed(&state, "memory:\n  provider: honcho\n");
    let output = cli(&state, &["memory", "reset", "--yes"]);
    assert!(output.status.success());
    assert!(stdout(&output).contains("Nothing to reset"));
}

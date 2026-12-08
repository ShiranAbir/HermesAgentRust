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

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn seed(state: &Path, name: &str) -> PathBuf {
    let output = cli(state, &["profile", "create", name]);
    assert!(output.status.success(), "{}", stderr(&output));
    state.join("profiles").join(name)
}

#[test]
fn prints_distribution_metadata_and_env_requirements() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("state");
    let profile = seed(&state, "coder");
    std::fs::write(
        profile.join("distribution.yaml"),
        "name: coder-dist\nversion: 1.2.3\ndescription: Routes kanban tasks.\nauthor: Alice\nlicense: MIT\nhermes_requires: '>=0.9'\nsource: git://example/repo\ninstalled_at: 2026-12-08T10:00:00Z\nenv_requires:\n  - name: OPENROUTER_API_KEY\n    required: true\n    description: Model access\n  - name: OPTIONAL_KEY\n    required: false\n    default: none\n",
    )
    .unwrap();

    let output = cli(&state, &["profile", "info", "coder"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("Distribution: coder-dist"), "{text}");
    assert!(text.contains("Version:      1.2.3"), "{text}");
    assert!(
        text.contains("Description:  Routes kanban tasks."),
        "{text}"
    );
    assert!(text.contains("Author:       Alice"), "{text}");
    assert!(text.contains("License:      MIT"), "{text}");
    assert!(text.contains("Requires:     Hermes >=0.9"), "{text}");
    assert!(text.contains("Source:       git://example/repo"), "{text}");
    assert!(
        text.contains("Installed:    2026-12-08T10:00:00Z"),
        "{text}"
    );
    assert!(
        text.contains("OPENROUTER_API_KEY (required) — Model access"),
        "{text}"
    );
    assert!(text.contains("OPTIONAL_KEY (optional)"), "{text}");
    assert!(text.contains("default: none"), "{text}");
}

#[test]
fn plain_profiles_and_errors_are_reported() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("state");
    let profile = seed(&state, "plain");

    let output = cli(&state, &["profile", "info", "plain"]);
    assert!(output.status.success());
    assert!(stdout(&output).contains("is not a distribution"));

    std::fs::write(profile.join("distribution.yaml"), "name: [\n").unwrap();
    let invalid = cli(&state, &["profile", "info", "plain"]);
    assert!(!invalid.status.success());
    assert!(stderr(&invalid).contains("parse"));

    let missing = cli(&state, &["profile", "info", "ghost"]);
    assert!(!missing.status.success());
    assert!(stderr(&missing).contains("does not exist"));
}

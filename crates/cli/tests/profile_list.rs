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
fn list_reports_each_profile_model() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    assert!(
        cli(&state, &["profile", "create", "alpha"])
            .status
            .success()
    );
    std::fs::write(
        profile(&state, "alpha").join("config.yaml"),
        "model:\n  default: alpha-model\n",
    )
    .unwrap();
    std::fs::write(
        state.join("config.yaml"),
        "model:\n  default: default-model\n",
    )
    .unwrap();
    assert!(cli(&state, &["profile", "use", "alpha"]).status.success());

    let listed = cli(&state, &["profile", "list"]);
    assert!(listed.status.success());
    let text = stdout(&listed);
    assert!(text.contains("alpha"), "{text}");
    assert!(text.contains("alpha-model"), "{text}");
    assert!(text.contains("default"), "{text}");
    assert!(text.contains("default-model"), "{text}");
    assert!(text.contains("Gateway"), "{text}");
    assert!(text.contains("stopped"), "{text}");
}

#[test]
fn list_marks_a_missing_model() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("config.yaml"), "{}\n").unwrap();
    let listed = cli(&state, &["profile", "list"]);
    assert!(listed.status.success());
    let text = stdout(&listed);
    assert!(text.contains("default"), "{text}");
    assert!(text.contains("\u{2014}"), "{text}");
}

#[cfg(unix)]
#[test]
fn list_reports_gateway_alias_and_distribution_columns() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let home = temporary.path().join("user-home");
    assert!(
        cli(&state, &["profile", "create", "alpha"])
            .status
            .success()
    );
    let alpha = profile(&state, "alpha");
    std::fs::write(
        alpha.join("distribution.yaml"),
        "name: demo-dist\nversion: 1.2.3\n",
    )
    .unwrap();
    let bin = home.join(".local/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(
        bin.join("alpha"),
        "#!/bin/sh\nexec hermes -p 'alpha' \"$@\"\n",
    )
    .unwrap();
    let mut child = Command::new("sleep").arg("30").spawn().unwrap();
    let pid = child.id();
    hermes_config::gateway_pid::write(&alpha, pid).unwrap();

    let listed = Command::new(env!("CARGO_BIN_EXE_hermes"))
        .arg("--state-dir")
        .arg(&state)
        .args(["profile", "list"])
        .env("HOME", &home)
        .output()
        .unwrap();
    assert!(listed.status.success());
    let text = stdout(&listed);
    assert!(text.contains("alpha"), "{text}");
    assert!(text.contains("running"), "{text}");
    assert!(text.contains("demo-dist@1.2.3"), "{text}");
    assert!(
        text.lines()
            .any(|line| line.contains("alpha") && line.contains("alpha")),
        "{text}"
    );
    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn use_reports_the_switched_profile() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    assert!(
        cli(&state, &["profile", "create", "alpha"])
            .status
            .success()
    );
    let used = cli(&state, &["profile", "use", "alpha"]);
    assert!(used.status.success());
    assert_eq!(stdout(&used).trim(), "Switched to: alpha");
}

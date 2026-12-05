#![forbid(unsafe_code)]

use std::path::Path;
use std::process::{Command, Output};

fn cli(state: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hermes"))
        .arg("--state-dir")
        .arg(state)
        .arg("approvals")
        .args(arguments)
        .output()
        .unwrap()
}

#[test]
fn imports_upstream_command_allowlist_idempotently() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path().join("state");
    let source = root.path().join("config.yaml");
    std::fs::write(
        &source,
        "command_allowlist:\n  - git status\n  - \"rm -rf *\"\n  - git status\n",
    )
    .unwrap();
    let import = || {
        cli(
            &state,
            &["import-allowlist", "--source", source.to_str().unwrap()],
        )
    };

    let first = import();
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(
        (report["entries"].as_u64(), report["imported"].as_u64()),
        (Some(2), Some(2))
    );

    let second: serde_json::Value = serde_json::from_slice(&import().stdout).unwrap();
    assert_eq!(second["imported"], 0);

    let listed = String::from_utf8(cli(&state, &["list"]).stdout).unwrap();
    assert_eq!(
        listed,
        "command_allowlist\tgit status\ncommand_allowlist\trm -rf *\n"
    );
}

#[test]
fn rejects_malformed_allowlist_without_importing_anything() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path().join("state");
    let source = root.path().join("config.yaml");
    std::fs::write(&source, "command_allowlist: [git status, 7]\n").unwrap();
    let output = cli(
        &state,
        &["import-allowlist", "--source", source.to_str().unwrap()],
    );
    assert!(!output.status.success());
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(message.contains("entry 2 is not a string"), "{message}");
    assert_eq!(
        String::from_utf8(cli(&state, &["list"]).stdout).unwrap(),
        ""
    );

    let missing = cli(
        &state,
        &["import-allowlist", "--source", "/nonexistent/config.yaml"],
    );
    assert!(!missing.status.success());
}

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use hermes_config::document::parse_document;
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
fn describe_reads_and_writes_the_profile_description() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    assert!(
        cli(&state, &["profile", "create", "alpha"])
            .status
            .success()
    );
    std::fs::write(
        profile(&state, "alpha").join("profile.yaml"),
        "display_name: Alpha\n",
    )
    .unwrap();

    let empty = cli(&state, &["profile", "describe", "alpha"]);
    assert!(empty.status.success());
    assert!(stdout(&empty).contains("(no description set for 'alpha')"));

    let set = cli(
        &state,
        &[
            "profile",
            "describe",
            "alpha",
            "--text",
            "Routes kanban tasks.",
        ],
    );
    assert!(
        set.status.success(),
        "{}",
        String::from_utf8_lossy(&set.stderr)
    );
    assert!(stdout(&set).contains("Description updated for 'alpha'."));
    let read = cli(&state, &["profile", "describe", "alpha"]);
    assert!(stdout(&read).contains("Routes kanban tasks."));

    let yaml = std::fs::read_to_string(profile(&state, "alpha").join("profile.yaml")).unwrap();
    let parsed = parse_document(&yaml).unwrap();
    assert_eq!(parsed["description"], "Routes kanban tasks.", "{yaml}");
    assert_eq!(
        parsed["description_auto"],
        serde_json::json!(false),
        "{yaml}"
    );
    assert_eq!(parsed["display_name"], "Alpha", "{yaml}");

    // A block-scalar description must be replaced, not left as orphaned indented lines.
    std::fs::write(
        profile(&state, "alpha").join("profile.yaml"),
        "name: alpha\ndescription: |\n  first line\n  second line\nversion: 1\n",
    )
    .unwrap();
    let replaced = cli(
        &state,
        &["profile", "describe", "alpha", "--text", "new text"],
    );
    assert!(
        replaced.status.success(),
        "{}",
        std::fs::read_to_string(profile(&state, "alpha").join("profile.yaml")).unwrap()
    );
    let yaml = std::fs::read_to_string(profile(&state, "alpha").join("profile.yaml")).unwrap();
    let parsed = parse_document(&yaml).unwrap();
    assert_eq!(parsed["description"], "new text", "{yaml}");
    assert_eq!(parsed["version"], serde_json::json!(1), "{yaml}");
    assert_eq!(parsed["name"], "alpha", "{yaml}");
}

#[test]
fn describe_handles_default_and_missing_profiles() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    std::fs::create_dir_all(&state).unwrap();
    let set = cli(
        &state,
        &[
            "profile",
            "describe",
            "default",
            "--text",
            "Launch profile.",
        ],
    );
    assert!(set.status.success());
    let read = cli(&state, &["profile", "describe", "default"]);
    assert!(stdout(&read).contains("Launch profile."));

    let missing = cli(&state, &["profile", "describe", "nope"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("unavailable"));
}

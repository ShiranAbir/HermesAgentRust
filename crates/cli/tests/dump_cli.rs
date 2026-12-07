#![forbid(unsafe_code)]

use std::path::Path;
use std::process::{Command, Output};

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

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn seed(state: &Path) -> std::path::PathBuf {
    let profile = state.join("profiles").join("coder");
    std::fs::create_dir_all(profile.join("skills/demo")).unwrap();
    std::fs::create_dir_all(profile.join("cron")).unwrap();
    std::fs::write(
        profile.join("config.yaml"),
        "model:\n  default: safe-model\n  provider: openrouter\nterminal:\n  backend: docker\nagent:\n  max_turns: 7\n",
    )
    .unwrap();
    std::fs::write(
        profile.join(".env"),
        "OPENROUTER_API_KEY=sk-or-v1-abcdefghijklmnop\nDEEPSEEK_API_KEY=short\n",
    )
    .unwrap();
    std::fs::write(profile.join("skills/demo/SKILL.md"), "# Demo\n").unwrap();
    std::fs::write(
        profile.join("cron/jobs.json"),
        r#"{"jobs":[{"enabled":true},{"enabled":false}]}"#,
    )
    .unwrap();
    profile
}

#[test]
fn dump_reports_the_supported_setup_fields_without_secrets() {
    let temp = TempDir::new().unwrap();
    let state = temp.path().join("home");
    seed(&state);
    let output = cli(&state, &["dump"]);
    assert!(output.status.success());
    let text = stdout(&output);
    for expected in [
        "--- hermes dump ---",
        "profile:          coder",
        "model:            safe-model",
        "provider:         openrouter",
        "terminal:         docker",
        "openrouter           set",
        "deepseek             set",
        "config_overrides:",
        "agent.max_turns: 7",
        "cron_jobs:          1 active / 2 total",
        "skills:             1",
    ] {
        assert!(text.contains(expected), "missing {expected:?}: {text}");
    }
    assert!(!text.contains("sk-or-v1-abcdefghijklmnop"), "{text}");
    assert!(!text.contains("short"), "{text}");
}

#[test]
fn show_keys_masks_credentials() {
    let temp = TempDir::new().unwrap();
    let state = temp.path().join("home");
    seed(&state);
    let output = cli(&state, &["dump", "--show-keys"]);
    assert!(output.status.success());
    let text = stdout(&output);
    assert!(text.contains("sk-o...mnop"), "{text}");
    assert!(text.contains("***"), "{text}");
    assert!(!text.contains("sk-or-v1-abcdefghijklmnop"), "{text}");
}

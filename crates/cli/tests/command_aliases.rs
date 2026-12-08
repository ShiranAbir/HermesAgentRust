#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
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
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn seed(state: &Path, config: &str, allowlist: &str, jobs: &str) -> PathBuf {
    let profile = state.join("profiles").join("coder");
    std::fs::create_dir_all(profile.join("cron")).unwrap();
    std::fs::write(profile.join("config.yaml"), config).unwrap();
    std::fs::write(profile.join("shell-hooks-allowlist.json"), allowlist).unwrap();
    std::fs::write(profile.join("cron/jobs.json"), jobs).unwrap();
    profile
}

#[test]
fn aliases_are_listed_in_help() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    seed(&state, "{}\n", r#"{"approvals":[]}"#, "[]");

    let cron = stdout(&cli(&state, &["cron", "--help"]));
    assert!(cron.contains("add"), "{cron}");
    assert!(cron.contains("rm"), "{cron}");
    assert!(cron.contains("delete"), "{cron}");
    assert!(cron.contains("history"), "{cron}");

    let mcp = stdout(&cli(&state, &["mcp", "--help"]));
    assert!(mcp.contains("ls"), "{mcp}");
    assert!(mcp.contains("rm"), "{mcp}");

    let hooks = stdout(&cli(&state, &["hooks", "--help"]));
    assert!(hooks.contains("ls"), "{hooks}");
    assert!(hooks.contains("remove"), "{hooks}");
    assert!(hooks.contains("rm"), "{hooks}");

    let fallback = stdout(&cli(&state, &["fallback", "--help"]));
    assert!(fallback.contains("ls"), "{fallback}");
}

#[test]
fn cron_add_delete_and_history_match_their_canonical_commands() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(
        &state,
        "{}\n",
        r#"{"approvals":[]}"#,
        r#"[{"id":"job-1","name":"First","schedule":"30m","enabled":true}]"#,
    );

    let added = stdout(&cli(&state, &["cron", "add", "30m", "check disk"]));
    assert!(added.contains("Created job:"), "{added}");
    let stored: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(profile.join("cron/jobs.json")).unwrap())
            .unwrap();
    assert_eq!(stored.as_array().unwrap().len(), 2);

    let removed = stdout(&cli(&state, &["cron", "delete", "job-1"]));
    assert!(removed.contains("Removed cron job 'job-1'."), "{removed}");
    let stored: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(profile.join("cron/jobs.json")).unwrap())
            .unwrap();
    assert_eq!(stored.as_array().unwrap().len(), 1);

    let history = stdout(&cli(&state, &["cron", "history"]));
    assert!(
        history.contains("No cron execution attempts recorded."),
        "{history}"
    );
}

#[test]
fn hooks_and_mcp_aliases_match_their_canonical_commands() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(
        &state,
        "hooks:\n  pre_tool_call:\n    - command: /opt/guard.sh\nmcp_servers:\n  ink:\n    url: https://mcp.ml.ink/mcp\n",
        r#"{"approvals":[{"event":"pre_tool_call","command":"/opt/guard.sh"}]}"#,
        "[]",
    );

    let listed = stdout(&cli(&state, &["hooks", "ls"]));
    assert!(listed.contains("/opt/guard.sh"), "{listed}");
    let revoked = stdout(&cli(&state, &["hooks", "remove", "/opt/guard.sh"]));
    assert!(revoked.contains("Revoked 1 allowlist entry"), "{revoked}");

    let mcp = stdout(&cli(&state, &["mcp", "ls"]));
    assert!(mcp.contains("ink  http  all  enabled"), "{mcp}");
    let removed = stdout(&cli(&state, &["mcp", "rm", "ink", "--yes"]));
    assert!(
        removed.contains("Removed 'ink' from config.yaml."),
        "{removed}"
    );
    let stored = std::fs::read_to_string(profile.join("config.yaml")).unwrap();
    assert!(!stored.contains("ink"), "{stored}");
}

#[test]
fn fallback_ls_matches_the_list_command() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    seed(
        &state,
        "fallback_providers:\n  - provider: deepseek\n    model: deepseek-chat\n",
        r#"{"approvals":[]}"#,
        "[]",
    );

    let listed = stdout(&cli(&state, &["fallback", "ls"]));
    assert!(listed.contains("deepseek-chat  (via deepseek)"), "{listed}");
}

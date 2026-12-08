#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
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

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

fn seed(state: &Path, auth: &str) -> PathBuf {
    let profile = state.join("profiles").join("coder");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(
        profile.join("config.yaml"),
        "model:\n  default: test\n  provider: openrouter\n",
    )
    .unwrap();
    std::fs::write(profile.join("auth.json"), auth).unwrap();
    profile
}

fn auth(profile: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(profile.join("auth.json")).unwrap()).unwrap()
}

#[test]
fn login_is_a_deprecation_notice() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    seed(
        &state,
        r#"{"providers": {"openrouter": {"type": "api-key"}}}"#,
    );

    let output = cli(
        &state,
        &["login", "--provider", "openrouter", "--no-browser"],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(
        text.contains("The 'hermes login' command has been removed."),
        "{text}"
    );
    assert!(
        text.contains("Use 'hermes auth' to manage credentials"),
        "{text}"
    );
}

#[test]
fn logout_clears_the_named_or_active_provider() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(
        &state,
        r#"{"active_provider": "openrouter", "providers": {"openrouter": {"type": "api-key"}, "anthropic": {"type": "api-key"}}}"#,
    );

    let named = cli(&state, &["logout", "--provider", "openrouter"]);
    assert!(named.status.success(), "{}", stderr(&named));
    assert!(stdout(&named).contains("Logged out 'openrouter'."));
    let stored = auth(&profile);
    assert!(stored["providers"].get("openrouter").is_none(), "{stored}");
    assert!(stored["providers"].get("anthropic").is_some(), "{stored}");

    std::fs::write(
        profile.join("auth.json"),
        r#"{"active_provider": "anthropic", "providers": {"anthropic": {"type": "api-key"}}}"#,
    )
    .unwrap();
    let active = cli(&state, &["logout"]);
    assert!(active.status.success(), "{}", stderr(&active));
    assert!(stdout(&active).contains("Logged out 'anthropic'."));
    assert!(auth(&profile)["providers"].get("anthropic").is_none());

    std::fs::write(profile.join("auth.json"), r#"{"providers": {}}"#).unwrap();
    std::fs::write(
        profile.join("config.yaml"),
        "model:\n  default: test\n  provider: openrouter\n",
    )
    .unwrap();
    let no_state = cli(&state, &["logout"]);
    assert!(no_state.status.success());
    assert!(stdout(&no_state).contains("No auth state found for openrouter."));

    std::fs::write(profile.join("config.yaml"), "model:\n  default: test\n").unwrap();
    let none = cli(&state, &["logout"]);
    assert!(none.status.success());
    assert!(stdout(&none).contains("No provider is currently logged in."));

    let unknown = cli(&state, &["logout", "--provider", "ghost"]);
    assert!(unknown.status.success());
    assert!(stdout(&unknown).contains("No auth state found for ghost."));
}

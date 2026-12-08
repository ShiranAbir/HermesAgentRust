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
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn seed(state: &Path, auth: &str) -> PathBuf {
    let profile = state.join("profiles").join("coder");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(profile.join("config.yaml"), "{}\n").unwrap();
    std::fs::write(profile.join("auth.json"), auth).unwrap();
    profile
}

#[test]
fn list_and_status_show_labels_without_secrets() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    seed(
        &state,
        r#"{
            "providers": {
                "anthropic": {"logged_in": true, "type": "oauth", "account": "a@example.com"},
                "openrouter": {"type": "api-key", "label": "main"}
            },
            "credential_pool": {
                "openrouter": [{"label": "key-1", "type": "api-key", "priority": 0, "api_key": "SECRET-VALUE"}]
            }
        }"#,
    );

    let listed = cli(&state, &["auth", "list"]);
    assert!(
        listed.status.success(),
        "{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let text = stdout(&listed);
    assert!(
        text.contains("anthropic  ✓ logged in  oauth  (a@example.com)"),
        "{text}"
    );
    assert!(
        text.contains("openrouter  — stored  api-key  (main)  pool=1"),
        "{text}"
    );
    assert!(!text.contains("SECRET-VALUE"), "{text}");

    let status = cli(&state, &["auth", "status", "openrouter"]);
    assert!(status.status.success());
    let text = stdout(&status);
    assert!(text.contains("openrouter: stored credential"), "{text}");
    assert!(text.contains("pool: 1 credential(s)"), "{text}");
    assert!(text.contains("key-1  api-key  priority=0"), "{text}");
    assert!(!text.contains("SECRET-VALUE"), "{text}");

    let filtered = cli(&state, &["auth", "list", "--provider", "anthropic"]);
    let text = stdout(&filtered);
    assert!(text.contains("anthropic"), "{text}");
    assert!(!text.contains("openrouter"), "{text}");
}

#[test]
fn missing_and_invalid_stores_are_handled() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = state.join("profiles").join("coder");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(profile.join("config.yaml"), "{}\n").unwrap();

    let empty = cli(&state, &["auth", "list"]);
    assert!(empty.status.success());
    assert!(stdout(&empty).contains("No stored credentials."));

    let missing = cli(&state, &["auth", "status", "anthropic"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("no stored credentials"));

    std::fs::write(profile.join("auth.json"), "{not json").unwrap();
    let invalid = cli(&state, &["auth", "list"]);
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("parse"));
}

#[test]
fn remove_and_logout_edit_the_store() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(
        &state,
        r#"{
            "providers": {
                "anthropic": {"logged_in": true, "type": "oauth"},
                "openrouter": {"type": "api-key"}
            },
            "credential_pool": {
                "openrouter": [
                    {"label": "key-1", "id": "id-1", "type": "api-key", "api_key": "SECRET-1"},
                    {"label": "key-2", "id": "id-2", "type": "api-key", "api_key": "SECRET-2"}
                ],
                "anthropic": [
                    {"label": "oauth-1", "type": "oauth", "priority": 0, "access_token": "SECRET-A"}
                ]
            }
        }"#,
    );

    let removed = cli(&state, &["auth", "remove", "openrouter", "key-1"]);
    assert!(
        removed.status.success(),
        "{}",
        String::from_utf8_lossy(&removed.stderr)
    );
    assert!(stdout(&removed).contains("Removed openrouter credential #1 (key-1)"));
    let stored: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(profile.join("auth.json")).unwrap()).unwrap();
    assert_eq!(
        stored["credential_pool"]["openrouter"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(
        !std::fs::read_to_string(profile.join("auth.json"))
            .unwrap()
            .contains("SECRET-1")
    );

    let by_id = cli(&state, &["auth", "remove", "openrouter", "id-2"]);
    assert!(by_id.status.success());
    let stored: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(profile.join("auth.json")).unwrap()).unwrap();
    assert!(
        stored["credential_pool"]["openrouter"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let missing = cli(&state, &["auth", "remove", "openrouter", "nope"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("no 'openrouter' credential"));

    let logout = cli(&state, &["auth", "logout", "anthropic"]);
    assert!(logout.status.success());
    assert!(stdout(&logout).contains("Logged out 'anthropic'."));
    let stored: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(profile.join("auth.json")).unwrap()).unwrap();
    assert!(stored["providers"].get("anthropic").is_none());
    assert!(
        stored["credential_pool"].get("anthropic").is_none(),
        "{stored}"
    );
    assert!(
        !std::fs::read_to_string(profile.join("auth.json"))
            .unwrap()
            .contains("SECRET-A")
    );

    std::fs::write(
        profile.join("auth.json"),
        r#"{"active_provider": "anthropic", "providers": {"anthropic": {"logged_in": true}}}"#,
    )
    .unwrap();
    let active = cli(&state, &["auth", "logout", "anthropic"]);
    assert!(active.status.success());
    let stored: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(profile.join("auth.json")).unwrap()).unwrap();
    assert!(stored.get("active_provider").is_none(), "{stored}");
    assert!(stored["providers"].get("anthropic").is_none(), "{stored}");

    let logout_missing = cli(&state, &["auth", "logout", "nope"]);
    assert!(!logout_missing.status.success());
    assert!(String::from_utf8_lossy(&logout_missing.stderr).contains("no stored credentials"));
}

#[test]
fn status_reports_pool_exhaustion_and_cooldowns() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    seed(
        &state,
        r#"{
            "providers": {"openrouter": {"type": "api-key"}},
            "credential_pool": {
                "openrouter": [
                    {
                        "id": "e1",
                        "label": "main",
                        "auth_type": "api_key",
                        "priority": 0,
                        "access_token": "SECRET",
                        "last_status": "exhausted",
                        "last_error_message": "quota exceeded",
                        "model_cooldowns": {"model-a": 60, "model-b": 120}
                    }
                ]
            }
        }"#,
    );

    let output = cli(&state, &["auth", "status", "openrouter"]);
    assert!(output.status.success());
    let text = stdout(&output);
    assert!(
        text.contains("main  api_key  priority=0  status=exhausted  (quota exceeded)"),
        "{text}"
    );
    assert!(text.contains("cooling down for 2 model(s)"), "{text}");
    assert!(!text.contains("SECRET"), "{text}");
}

#[test]
fn list_reports_pool_exhaustion_and_reset_hints() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    seed(
        &state,
        r#"{
            "providers": {"openrouter": {"type": "api-key"}},
            "credential_pool": {
                "openrouter": [
                    {"label": "one", "last_status": "exhausted", "model_cooldowns": {"m": 1}},
                    {"label": "two", "last_status": "ok"}
                ]
            }
        }"#,
    );

    let output = cli(&state, &["auth", "list", "--provider", "openrouter"]);
    assert!(output.status.success());
    let text = stdout(&output);
    assert!(text.contains("pool=2  exhausted=1"), "{text}");
    assert!(
        text.contains("`hermes auth reset openrouter` clears them now"),
        "{text}"
    );

    seed(
        &state,
        r#"{"providers": {"openrouter": {"type": "api-key"}}, "credential_pool": {"openrouter": [{"label": "one", "last_status": "ok"}]}}"#,
    );
    let clean = stdout(&cli(&state, &["auth", "list", "--provider", "openrouter"]));
    assert!(!clean.contains("exhausted="), "{clean}");
    assert!(!clean.contains("Model cooldowns"), "{clean}");
}

#[test]
fn refresh_disconnect_and_upgrade_report_the_unported_paths() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    seed(
        &state,
        r#"{
            "credential_pool": {
                "openrouter": [{"label": "key", "auth_type": "api_key", "access_token": "SECRET"}],
                "anthropic": [{"label": "oauth", "auth_type": "oauth", "access_token": "TOKEN"}],
                "deepseek": [
                    {"label": "one", "auth_type": "oauth"},
                    {"label": "two", "auth_type": "oauth"}
                ]
            }
        }"#,
    );

    let api_key = cli(&state, &["auth", "refresh", "openrouter"]);
    assert!(!api_key.status.success());
    assert!(String::from_utf8_lossy(&api_key.stderr).contains("not a refreshable OAuth"));

    let oauth = cli(&state, &["auth", "refresh", "anthropic"]);
    assert!(!oauth.status.success());
    assert!(String::from_utf8_lossy(&oauth.stderr).contains("refresh is not ported"));

    let ambiguous = cli(&state, &["auth", "refresh", "deepseek"]);
    assert!(!ambiguous.status.success());
    assert!(String::from_utf8_lossy(&ambiguous.stderr).contains("has 2 credentials"));

    let empty = cli(&state, &["auth", "refresh", "nous"]);
    assert!(!empty.status.success());
    assert!(String::from_utf8_lossy(&empty.stderr).contains("no nous credentials"));

    let disconnect = cli(&state, &["auth", "disconnect", "openrouter"]);
    assert!(!disconnect.status.success());
    assert!(String::from_utf8_lossy(&disconnect.stderr).contains("use `hermes auth logout"));

    let upgrade = cli(&state, &["auth", "upgrade"]);
    assert!(!upgrade.status.success());
    assert!(String::from_utf8_lossy(&upgrade.stderr).contains("upgrade is not ported"));
}

#[test]
fn removing_an_env_sourced_credential_cleans_the_env_file() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(
        &state,
        r#"{"credential_pool": {"openrouter": [{"label": "env-key", "source": "env", "access_token": "SECRET"}]}}"#,
    );
    std::fs::write(
        profile.join(".env"),
        "OPENROUTER_API_KEY=sk-test\nOTHER_KEY=keep\n",
    )
    .unwrap();

    let output = cli(&state, &["auth", "remove", "openrouter", "1"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = stdout(&output);
    assert!(
        text.contains("Removed OPENROUTER_API_KEY from .env."),
        "{text}"
    );
    let env = std::fs::read_to_string(profile.join(".env")).unwrap();
    assert!(!env.contains("OPENROUTER_API_KEY"), "{env}");
    assert!(env.contains("OTHER_KEY=keep"), "{env}");

    seed(
        &state,
        r#"{"credential_pool": {"openrouter": [{"label": "manual", "source": "manual", "access_token": "SECRET"}]}}"#,
    );
    let manual = stdout(&cli(&state, &["auth", "remove", "openrouter", "0"]));
    assert!(!manual.contains("from .env"), "{manual}");
}

#[test]
fn logout_resets_a_matching_config_provider() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(
        &state,
        r#"{"active_provider": "openrouter", "providers": {"openrouter": {"type": "api-key"}}}"#,
    );
    std::fs::write(
        profile.join("config.yaml"),
        "model:\n  provider: openrouter\n  base_url: https://custom.example/v1\n  default: safe-model\n",
    )
    .unwrap();
    std::fs::write(profile.join(".env"), "OPENROUTER_API_KEY=sk-or-test\n").unwrap();

    let output = cli(&state, &["auth", "logout", "openrouter"]);
    assert!(output.status.success());
    let text = stdout(&output);
    assert!(text.contains("Logged out 'openrouter'."), "{text}");
    assert!(
        text.contains("Hermes will use OpenRouter for inference."),
        "{text}"
    );
    let config = hermes_config::document::parse_document(
        &std::fs::read_to_string(profile.join("config.yaml")).unwrap(),
    )
    .unwrap();
    assert_eq!(config["model"]["provider"], "auto");
    assert_eq!(config["model"]["base_url"], "https://openrouter.ai/api/v1");
    assert_eq!(config["model"]["default"], "safe-model");

    std::fs::write(
        profile.join("auth.json"),
        r#"{"providers": {"openrouter": {"type": "api-key"}}}"#,
    )
    .unwrap();
    std::fs::write(
        profile.join("config.yaml"),
        "model:\n  provider: anthropic\n  default: safe-model\n",
    )
    .unwrap();
    let unchanged = cli(&state, &["auth", "logout", "openrouter"]);
    assert!(unchanged.status.success());
    assert!(
        stdout(&unchanged).contains("Model provider configuration was unchanged."),
        "{}",
        stdout(&unchanged)
    );
    let config = hermes_config::document::parse_document(
        &std::fs::read_to_string(profile.join("config.yaml")).unwrap(),
    )
    .unwrap();
    assert_eq!(config["model"]["provider"], "anthropic");
}

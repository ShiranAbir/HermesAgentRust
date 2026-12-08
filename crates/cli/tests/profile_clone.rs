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

fn profile(state: &Path, name: &str) -> PathBuf {
    state.join("profiles").join(name)
}

#[test]
fn clone_copies_config_env_soul_and_skills() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    assert!(
        cli(&state, &["profile", "create", "alpha"])
            .status
            .success()
    );
    let alpha = profile(&state, "alpha");
    std::fs::write(
        alpha.join("config.yaml"),
        "model:\n  default: alpha-model\n",
    )
    .unwrap();
    std::fs::write(alpha.join(".env"), "OPENROUTER_API_KEY=sk-test\n").unwrap();
    std::fs::write(alpha.join("SOUL.md"), "Persona\n").unwrap();
    std::fs::create_dir_all(alpha.join("skills/demo")).unwrap();
    std::fs::write(alpha.join("skills/demo/SKILL.md"), "# Demo\n").unwrap();
    std::fs::write(alpha.join("sessions.sqlite3"), b"db").unwrap();
    assert!(cli(&state, &["profile", "use", "alpha"]).status.success());

    let created = cli(&state, &["profile", "create", "beta", "--clone"]);
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    let beta = profile(&state, "beta");
    assert_eq!(
        std::fs::read_to_string(beta.join("config.yaml")).unwrap(),
        "model:\n  default: alpha-model\n"
    );
    assert!(beta.join(".env").is_file());
    assert!(beta.join("SOUL.md").is_file());
    assert!(beta.join("skills/demo/SKILL.md").is_file());
    assert!(!beta.join("sessions.sqlite3").exists());
}

#[test]
fn plain_create_does_not_copy() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    assert!(
        cli(&state, &["profile", "create", "alpha"])
            .status
            .success()
    );
    std::fs::write(profile(&state, "alpha").join(".env"), "KEY=x\n").unwrap();
    assert!(cli(&state, &["profile", "use", "alpha"]).status.success());

    let created = cli(&state, &["profile", "create", "gamma"]);
    assert!(created.status.success());
    assert!(!profile(&state, "gamma").join(".env").exists());
    let config = std::fs::read_to_string(profile(&state, "gamma").join("config.yaml")).unwrap();
    assert!(config.contains("model:"), "{config}");
    assert!(!config.contains("{}"), "{config}");
}

#[test]
fn clone_all_copies_full_state_except_history_cron_and_snapshots() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    assert!(
        cli(&state, &["profile", "create", "alpha"])
            .status
            .success()
    );
    let alpha = profile(&state, "alpha");
    std::fs::write(
        alpha.join("config.yaml"),
        "model:\n  default: alpha-model\n",
    )
    .unwrap();
    std::fs::write(alpha.join(".env"), "OPENROUTER_API_KEY=sk-test\n").unwrap();
    std::fs::write(alpha.join("SOUL.md"), "Persona\n").unwrap();
    std::fs::write(alpha.join("profile.yaml"), "display_name: Alpha\n").unwrap();
    std::fs::create_dir_all(alpha.join("skills/demo")).unwrap();
    std::fs::write(alpha.join("skills/demo/SKILL.md"), "# Demo\n").unwrap();
    std::fs::create_dir_all(alpha.join("plugins/local")).unwrap();
    std::fs::write(alpha.join("plugins/local/manifest.json"), "{}\n").unwrap();
    std::fs::write(alpha.join("sessions.sqlite3"), b"db").unwrap();
    std::fs::write(alpha.join("sessions.sqlite3.bak-1"), b"backup").unwrap();
    std::fs::write(alpha.join("gateway.pid"), "{\"pid\": 123}\n").unwrap();
    std::fs::write(
        alpha.join("auth.json"),
        r#"{"providers":{"anthropic":{"refresh_token":"grant"},"openrouter":{"api_key":"sk-test"}},"credential_pool":{"anthropic":[{"type":"oauth","access_token":"grant"}],"openrouter":[{"type":"api-key","api_key":"sk-test"}]}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(alpha.join("cron")).unwrap();
    std::fs::write(alpha.join("cron/jobs.json"), "{}\n").unwrap();
    std::fs::create_dir_all(alpha.join("backups")).unwrap();
    std::fs::write(alpha.join("backups/x"), "x").unwrap();
    std::fs::create_dir_all(alpha.join("state-snapshots")).unwrap();
    std::fs::write(alpha.join("state-snapshots/y"), "y").unwrap();
    std::fs::create_dir_all(alpha.join("logs")).unwrap();
    std::fs::write(alpha.join("logs/agent.log"), "log").unwrap();
    assert!(cli(&state, &["profile", "use", "alpha"]).status.success());

    let created = cli(&state, &["profile", "create", "beta", "--clone-all"]);
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    let beta = profile(&state, "beta");
    assert_eq!(
        std::fs::read_to_string(beta.join("config.yaml")).unwrap(),
        "model:\n  default: alpha-model\n"
    );
    assert!(beta.join(".env").is_file());
    assert!(beta.join("SOUL.md").is_file());
    assert!(beta.join("profile.yaml").is_file());
    assert!(beta.join("skills/demo/SKILL.md").is_file());
    assert!(beta.join("plugins/local/manifest.json").is_file());
    for excluded in [
        "sessions.sqlite3",
        "sessions.sqlite3.bak-1",
        "gateway.pid",
        "cron",
        "backups",
        "state-snapshots",
        "logs",
    ] {
        assert!(!beta.join(excluded).exists(), "{excluded} was copied");
    }

    // Single-use OAuth grants are not forked; API keys stay.
    let auth: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(beta.join("auth.json")).unwrap()).unwrap();
    assert!(auth["providers"].get("anthropic").is_none(), "{auth}");
    assert_eq!(auth["providers"]["openrouter"]["api_key"], "sk-test");
    assert!(auth["credential_pool"].get("anthropic").is_none(), "{auth}");
    assert_eq!(
        auth["credential_pool"]["openrouter"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(beta.join(".env"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}

#[test]
fn clone_all_from_default_does_not_recurse_into_profiles() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    assert!(
        cli(&state, &["profile", "create", "alpha"])
            .status
            .success()
    );
    // The default profile is the state root; `profiles/` must not be copied into the clone.
    let created = cli(&state, &["profile", "create", "beta", "--clone-all"]);
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    let beta = profile(&state, "beta");
    assert!(beta.is_dir());
    assert!(!beta.join("profiles").exists());
}

#[test]
fn clone_from_selects_another_profile() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    assert!(
        cli(&state, &["profile", "create", "alpha"])
            .status
            .success()
    );
    assert!(cli(&state, &["profile", "create", "beta"]).status.success());
    std::fs::write(
        profile(&state, "alpha").join("config.yaml"),
        "model:\n  default: alpha-model\n",
    )
    .unwrap();
    std::fs::write(
        profile(&state, "beta").join("config.yaml"),
        "model:\n  default: beta-model\n",
    )
    .unwrap();
    assert!(cli(&state, &["profile", "use", "beta"]).status.success());

    let created = cli(
        &state,
        &["profile", "create", "gamma", "--clone-from", "alpha"],
    );
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(profile(&state, "gamma").join("config.yaml")).unwrap(),
        "model:\n  default: alpha-model\n"
    );
}

#[test]
fn create_description_and_no_skills_flags_are_written() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let created = cli(
        &state,
        &[
            "profile",
            "create",
            "alpha",
            "--description",
            "Demo profile",
            "--no-skills",
        ],
    );
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    assert!(
        String::from_utf8_lossy(&created.stdout).contains("No bundled skills will be seeded"),
        "{}",
        String::from_utf8_lossy(&created.stdout)
    );
    let alpha = profile(&state, "alpha");
    assert!(alpha.join(".no-bundled-skills").is_file());
    let meta = hermes_config::document::parse_document(
        &std::fs::read_to_string(alpha.join("profile.yaml")).unwrap(),
    )
    .unwrap();
    assert_eq!(meta["description"], "Demo profile");
}

#[test]
fn clone_refuses_no_skills() {
    let temp = TempDir::new().unwrap();
    let state = temp.path().join("home");
    assert!(
        cli(&state, &["profile", "create", "alpha"])
            .status
            .success()
    );
    let profile = profile(&state, "alpha");
    std::fs::write(profile.join("SOUL.md"), "Persona\n").unwrap();
    assert!(cli(&state, &["profile", "use", "alpha"]).status.success());
    let output = cli(
        &state,
        &["profile", "create", "beta", "--clone", "--no-skills"],
    );
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("cannot be combined"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use hermes_config::document::{get_path, parse_document};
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

fn seed(state: &Path, config: &str) -> PathBuf {
    let profile = state.join("profiles").join("coder");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(profile.join("config.yaml"), config).unwrap();
    profile
}

fn config(profile: &Path) -> Value {
    parse_document(&std::fs::read_to_string(profile.join("config.yaml")).unwrap()).unwrap()
}

#[test]
fn lists_builtin_and_user_skins_and_switches() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state, "display:\n  skin: mono\n");
    std::fs::create_dir_all(profile.join("skins")).unwrap();
    std::fs::write(
        profile.join("skins/custom.yaml"),
        "name: custom\ndescription: My custom skin\ncolors:\n  ui_accent: '#112233'\n",
    )
    .unwrap();
    std::fs::write(
        profile.join("skins/dup.yaml"),
        "name: ares\ndescription: Shadowed\n",
    )
    .unwrap();

    let listed = stdout(&cli(&state, &["skin", "list"]));
    assert!(listed.contains("* mono"), "{listed}");
    assert!(listed.contains("default"), "{listed}");
    assert!(listed.contains("builtin"), "{listed}");
    assert!(listed.contains("custom"), "{listed}");
    assert!(listed.contains("user"), "{listed}");
    assert!(listed.contains("My custom skin"), "{listed}");
    assert_eq!(listed.matches("ares").count(), 1, "{listed}");
    assert!(!listed.contains("Shadowed"), "{listed}");

    let used = cli(&state, &["skin", "use", "ares"]);
    assert!(used.status.success(), "{}", stderr(&used));
    assert!(
        stdout(&used).contains("\u{2713} active skin \u{2192} ares (live within ~1s)"),
        "{}",
        stdout(&used)
    );
    assert_eq!(config(&profile)["display"]["skin"], "ares");

    let unknown = cli(&state, &["skin", "use", "nope"]);
    assert_eq!(unknown.status.code(), Some(1));
    assert!(
        stderr(&unknown).contains("Unknown skin: nope"),
        "{}",
        stderr(&unknown)
    );
}

#[test]
fn set_forks_builtins_and_edits_user_skins_in_place() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state, "display:\n  skin: ares\n");

    let forked = cli(&state, &["skin", "set", "ui_accent", "#00FFFF"]);
    assert!(forked.status.success(), "{}", stderr(&forked));
    assert!(
        stdout(&forked).contains("\u{2713} ui_accent = #00FFFF in"),
        "{}",
        stdout(&forked)
    );
    let custom = profile.join("skins/ares-custom.yaml");
    assert!(custom.is_file());
    let stored = parse_document(&std::fs::read_to_string(&custom).unwrap()).unwrap();
    assert_eq!(stored["name"], "ares-custom");
    assert_eq!(stored["description"], "ares + custom ui_accent");
    assert_eq!(stored["colors"]["ui_accent"], "#00FFFF");
    assert_eq!(config(&profile)["display"]["skin"], "ares-custom");

    let invalid = cli(&state, &["skin", "set", "ui_accent", "not-a-color"]);
    assert_eq!(invalid.status.code(), Some(1));
    assert!(
        stderr(&invalid).contains("is not a #rrggbb hex color"),
        "{}",
        stderr(&invalid)
    );

    let targeted = cli(
        &state,
        &["skin", "set", "ui_tool", "#123456", "--skin", "ares-custom"],
    );
    assert!(targeted.status.success(), "{}", stderr(&targeted));
    let stored = parse_document(&std::fs::read_to_string(&custom).unwrap()).unwrap();
    assert_eq!(stored["colors"]["ui_tool"], "#123456");
    assert_eq!(stored["colors"]["ui_accent"], "#00FFFF");
    assert_eq!(config(&profile)["display"]["skin"], "ares-custom");

    std::fs::create_dir_all(profile.join("skins")).unwrap();
    std::fs::write(
        profile.join("skins/custom.yaml"),
        "name: custom\ndescription: Mine\ncolors:\n  ui_accent: '#111111'\n",
    )
    .unwrap();
    let user = cli(
        &state,
        &["skin", "set", "ui_accent", "#222222", "--skin", "custom"],
    );
    assert!(user.status.success(), "{}", stderr(&user));
    let stored =
        parse_document(&std::fs::read_to_string(profile.join("skins/custom.yaml")).unwrap())
            .unwrap();
    assert_eq!(stored["colors"]["ui_accent"], "#222222");
    assert_eq!(stored["description"], "Mine");
    assert_eq!(
        get_path(&config(&profile), "display.skin")
            .unwrap()
            .unwrap(),
        "ares-custom"
    );
}

#[test]
fn set_refuses_a_skin_name_that_escapes_the_profile() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state, "model:\n  default: x\n");
    let output = cli(
        &state,
        &[
            "skin",
            "set",
            "ui_accent",
            "#00FFFF",
            "--skin",
            "../../escape",
        ],
    );
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("invalid skin name"),
        "{}",
        stderr(&output)
    );
    assert!(!state.join("profiles/escape-custom.yaml").exists());
    assert!(config(&profile).get("display").is_none());
}

use std::process::{Command, Output};

use tempfile::TempDir;

fn inspect(state: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hermes"))
        .args(["--state-dir"])
        .arg(state)
        .args(["skills"])
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn inspect_shows_local_skill_metadata_and_a_bounded_preview() {
    let temp = TempDir::new().unwrap();
    let state = temp.path().join("home");
    let skill = state.join("skills").join("writing").join("drafting");
    std::fs::create_dir_all(&skill).unwrap();
    let content = format!(
        "---\nname: Draft Helper\ndescription: Writes concise drafts.\n---\n{}\n",
        (1..=55)
            .map(|line| format!("Preview line {line}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    std::fs::write(skill.join("SKILL.md"), &content).unwrap();

    let output = inspect(&state, &["inspect", "Draft Helper", "--json"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["name"], "Draft Helper");
    assert_eq!(value["path"], "writing/drafting");
    assert_eq!(value["description"], "Writes concise drafts.");
    let preview = value["skill_md_preview"].as_str().unwrap();
    assert!(preview.contains("Preview line 1"));
    // The documented 50-line preview includes the YAML frontmatter at the top.
    assert!(preview.contains("Preview line 46"));
    assert!(!preview.contains("Preview line 47"));
    assert!(preview.contains("preview truncated"));

    let alias = inspect(&state, &["show", "writing/drafting"]);
    assert!(
        alias.status.success(),
        "{}",
        String::from_utf8_lossy(&alias.stderr)
    );
    assert!(String::from_utf8_lossy(&alias.stdout).contains("Draft Helper"));
    assert_eq!(
        std::fs::read_to_string(skill.join("SKILL.md")).unwrap(),
        content
    );
}

#[test]
fn inspect_requires_a_unique_installed_local_name() {
    let temp = TempDir::new().unwrap();
    let state = temp.path().join("home");
    for category in ["writing", "research"] {
        let skill = state.join("skills").join(category).join("drafting");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "---\nname: Helper\n---\nBody\n").unwrap();
    }

    let ambiguous = inspect(&state, &["inspect", "Helper"]);
    assert!(!ambiguous.status.success());
    assert!(String::from_utf8_lossy(&ambiguous.stderr).contains("ambiguous"));

    let absent = inspect(&state, &["inspect", "remote/identifier"]);
    assert!(!absent.status.success());
    assert!(String::from_utf8_lossy(&absent.stderr).contains("no profile-local skill"));
}

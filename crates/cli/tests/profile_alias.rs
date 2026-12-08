use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

fn cli(state: &Path, home: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hermes"))
        .arg("--state-dir")
        .arg(state)
        .args(arguments)
        .env("HOME", home)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn seed(state: &Path, home: &Path, name: &str) -> PathBuf {
    let output = cli(state, home, &["profile", "create", name]);
    assert!(output.status.success(), "{}", stderr(&output));
    state.join("profiles").join(name)
}

#[test]
fn creates_custom_and_default_wrappers() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("state");
    let home = temporary.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    seed(&state, &home, "coder");

    let output = cli(&state, &home, &["profile", "alias", "coder"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let wrapper = home.join(".local/bin/coder");
    assert!(wrapper.is_file());
    assert!(stdout(&output).contains("Alias created"));
    let text = std::fs::read_to_string(&wrapper).unwrap();
    assert!(text.contains("#!/bin/sh"), "{text}");
    assert!(text.contains("-p 'coder'"), "{text}");
    assert!(text.contains("\"$@\""), "{text}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert!(std::fs::metadata(&wrapper).unwrap().permissions().mode() & 0o111 != 0);
    }

    let custom = cli(
        &state,
        &home,
        &["profile", "alias", "coder", "--name", "work"],
    );
    assert!(custom.status.success(), "{}", stderr(&custom));
    let custom_wrapper = home.join(".local/bin/work");
    assert!(custom_wrapper.is_file());
    assert!(
        std::fs::read_to_string(&custom_wrapper)
            .unwrap()
            .contains("-p 'coder'")
    );

    let removed = cli(
        &state,
        &home,
        &["profile", "alias", "coder", "--name", "work", "--remove"],
    );
    assert!(removed.status.success(), "{}", stderr(&removed));
    assert!(!custom_wrapper.exists());
    assert!(stdout(&removed).contains("Removed alias 'work'"));

    let missing_alias = cli(
        &state,
        &home,
        &["profile", "alias", "coder", "--name", "work", "--remove"],
    );
    assert!(missing_alias.status.success());
    assert!(stdout(&missing_alias).contains("No alias 'work' found"));
}

#[test]
fn rejects_collisions_invalid_names_and_missing_profiles() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("state");
    let home = temporary.path().join("home");
    std::fs::create_dir_all(home.join(".local/bin")).unwrap();
    seed(&state, &home, "coder");
    seed(&state, &home, "other");

    std::fs::write(home.join(".local/bin/taken"), "#!/bin/sh\necho no\n").unwrap();
    let collision = cli(
        &state,
        &home,
        &["profile", "alias", "coder", "--name", "taken"],
    );
    assert!(!collision.status.success());
    assert!(stderr(&collision).contains("collides with an existing command"));

    let profile_collision = cli(
        &state,
        &home,
        &["profile", "alias", "coder", "--name", "other"],
    );
    assert!(!profile_collision.status.success());
    assert!(stderr(&profile_collision).contains("collides with an existing profile name"));

    let invalid = cli(
        &state,
        &home,
        &["profile", "alias", "coder", "--name", "../escape"],
    );
    assert!(!invalid.status.success());
    assert!(stderr(&invalid).contains("invalid alias name"));

    let missing = cli(&state, &home, &["profile", "alias", "ghost"]);
    assert!(!missing.status.success());
    assert!(stderr(&missing).contains("does not exist"));

    let orphan = cli(&state, &home, &["profile", "alias", "ghost", "--remove"]);
    assert!(!orphan.status.success());
    assert!(stderr(&orphan).contains("no alias 'ghost' and no profile 'ghost'"));
}

#[test]
fn rename_and_delete_follow_wrapper_aliases() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("state");
    let home = temporary.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    seed(&state, &home, "coder");

    let alias = cli(&state, &home, &["profile", "alias", "coder"]);
    assert!(alias.status.success(), "{}", stderr(&alias));
    let old_wrapper = home.join(".local/bin/coder");
    assert!(old_wrapper.is_file());

    let renamed = cli(&state, &home, &["profile", "rename", "coder", "dev"]);
    assert!(renamed.status.success(), "{}", stderr(&renamed));
    assert!(!old_wrapper.exists());
    let new_wrapper = home.join(".local/bin/dev");
    assert!(new_wrapper.is_file());
    assert!(
        std::fs::read_to_string(&new_wrapper)
            .unwrap()
            .contains("-p 'dev'")
    );

    let deleted = cli(&state, &home, &["profile", "delete", "dev", "--yes"]);
    assert!(deleted.status.success(), "{}", stderr(&deleted));
    assert!(!new_wrapper.exists());
}

#[test]
fn alias_rejects_a_name_already_on_path() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("state");
    let home = temporary.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    seed(&state, &home, "coder");
    let output = cli(
        &state,
        &home,
        &["profile", "alias", "coder", "--name", "ls"],
    );
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("collides with an existing command"),
        "{}",
        stderr(&output)
    );
}

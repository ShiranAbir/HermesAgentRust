//! `hermes profile alias <name> [--name <alias>] [--remove]` — wrapper scripts under `~/.local/bin`.
//!
//! Ports `hermes_cli/profile_cmd.py::_profile_alias` and
//! `hermes_cli/profiles.py::{create_wrapper_script,remove_wrapper_script}`. Wrappers run
//! `hermes -p <profile> "$@"`; alias collision and PATH checks match the upstream intent.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::profiles::Profiles;

fn wrapper_dir() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join(".local").join("bin"))
}

fn validate_alias(name: &str) -> Result<String> {
    let name = name.trim().to_lowercase();
    let bytes = name.as_bytes();
    if bytes.is_empty()
        || bytes.len() > 64
        || !bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        || !bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        bail!(
            "invalid alias name '{name}'. Use a name of up to 64 letters, numbers, hyphens or underscores"
        );
    }
    Ok(name)
}

fn is_our_wrapper(path: &Path) -> bool {
    fs::read_to_string(path)
        .map(|text| text.starts_with("#!") && text.contains("hermes") && text.contains(" -p "))
        .unwrap_or(false)
}

fn check_collision(alias: &str, target: &str, profiles: &Profiles) -> Result<()> {
    let path = wrapper_dir()?.join(alias);
    if path.exists() && !is_our_wrapper(&path) {
        bail!(
            "alias '{alias}' collides with an existing command at {}",
            path.display()
        );
    }
    if alias != target && profiles.list(None)?.iter().any(|(name, _)| name == alias) {
        bail!("alias '{alias}' collides with an existing profile name");
    }
    if let Some(found) = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .map(|dir| dir.join(alias))
        .find(|candidate| candidate.exists() && !is_our_wrapper(candidate))
    {
        bail!(
            "alias '{alias}' collides with an existing command at {}",
            found.display()
        );
    }
    Ok(())
}

fn path_contains(dir: &Path) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|entry| entry == dir))
}

/// Create a wrapper for `profile`, optionally under a custom alias name.
pub fn create(root: &Path, profile: &str, alias: Option<&str>) -> Result<()> {
    let profiles = Profiles::at(root.to_owned())?;
    let details = profiles
        .show_details(profile)
        .with_context(|| format!("profile '{profile}' does not exist"))?;
    let target = details.name;
    let alias = validate_alias(alias.unwrap_or(&target))?;
    check_collision(&alias, &target, &profiles)?;
    let dir = wrapper_dir()?;
    fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let path = dir.join(&alias);
    let mut temporary = tempfile::NamedTempFile::new_in(&dir)?;
    let hermes = which_hermes();
    writeln!(
        temporary,
        "#!/bin/sh\nexec {} -p {} \"$@\"",
        shell_quote(&hermes),
        shell_quote(&target)
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temporary
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o755))?;
    }
    temporary.persist(&path).context("write profile wrapper")?;
    println!("✓ Alias created: {}", path.display());
    if !path_contains(&dir) {
        println!("⚠ {} is not in your PATH.", dir.display());
    }
    Ok(())
}

/// Remove the default wrapper for a profile if it exists. Returns whether one was removed.
pub fn remove_for_profile(profile: &str) -> Result<bool> {
    let alias = validate_alias(profile)?;
    let path = wrapper_dir()?.join(&alias);
    if is_our_wrapper(&path) {
        fs::remove_file(&path).context("remove profile wrapper")?;
        return Ok(true);
    }
    Ok(false)
}

/// Remove a wrapper alias, reporting whether it existed.
pub fn remove(root: &Path, profile: &str, alias: Option<&str>) -> Result<()> {
    let profiles = Profiles::at(root.to_owned())?;
    let exists = profiles.show_details(profile).is_ok();
    let alias = validate_alias(alias.unwrap_or(profile))?;
    let path = wrapper_dir()?.join(&alias);
    if is_our_wrapper(&path) {
        fs::remove_file(&path).context("remove profile wrapper")?;
        println!("✓ Removed alias '{alias}'");
    } else if !exists {
        bail!("no alias '{alias}' and no profile '{profile}'");
    } else {
        println!("No alias '{alias}' found to remove.");
    }
    Ok(())
}

fn which_hermes() -> String {
    std::env::var_os("PATH")
        .and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|dir| dir.join("hermes"))
                .find(|path| path.is_file())
        })
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "hermes".to_owned())
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The wrapper alias that targets `profile`, if one exists.
pub fn alias_for_profile(profile: &str) -> Option<String> {
    let dir = wrapper_dir().ok()?;
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        if !is_our_wrapper(&path) {
            continue;
        }
        if text.contains(&format!("-p '{profile}'")) || text.contains(&format!("-p {profile} ")) {
            return path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned);
        }
    }
    None
}

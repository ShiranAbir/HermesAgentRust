//! `hermes skills trust|untrust [path]` — manage `skills.trusted_project_dirs`.
//!
//! Ports `hermes_cli/main_agent_cmds.py::_cmd_skills_trust`: trust a project root so its
//! repo-local skills load, or revoke it. With no path, the nearest ancestor holding `.git` is
//! used. Project-skill loading itself remains a gap in the runtime.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use hermes_config::document as doc;
use serde_json::json;

fn project_root(explicit: Option<&str>) -> Result<PathBuf> {
    if let Some(path) = explicit {
        let root = PathBuf::from(path);
        let root = fs::canonicalize(&root)
            .with_context(|| format!("resolve project path {}", root.display()))?;
        if !root.is_dir() {
            bail!("not a directory: {}", root.display());
        }
        return Ok(root);
    }
    let mut current = std::env::current_dir().context("read the current directory")?;
    loop {
        if current.join(".git").exists() {
            return Ok(fs::canonicalize(&current).unwrap_or(current));
        }
        if !current.pop() {
            bail!("not inside a git checkout; pass the project root path explicitly");
        }
    }
}

fn trusted_dirs(text: &str) -> Vec<String> {
    doc::parse_document(text)
        .ok()
        .and_then(|config| {
            doc::get_path(&config, "skills.trusted_project_dirs")
                .ok()
                .flatten()
                .cloned()
        })
        .map(|value| match value {
            serde_json::Value::Array(entries) => entries
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_owned)
                .collect(),
            serde_json::Value::String(text) => text
                .split([',', '\n'])
                .map(str::trim)
                .filter(|entry| !entry.is_empty())
                .map(str::to_owned)
                .collect(),
            _ => Vec::new(),
        })
        .unwrap_or_default()
}

fn same(entry: &str, root: &Path) -> bool {
    fs::canonicalize(entry)
        .map(|entry| entry == root)
        .unwrap_or_else(|_| Path::new(entry) == root)
}

fn count_project_skills(root: &Path) -> usize {
    let mut count = 0;
    for base in [".hermes/skills", ".agents/skills"] {
        let dir = root.join(base);
        if dir.is_dir() {
            count += walk_skill_md(&dir);
        }
    }
    count
}

fn walk_skill_md(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .filter_map(|entry| entry.ok())
        .map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                walk_skill_md(&path)
            } else if path.file_name().is_some_and(|name| name == "SKILL.md") {
                1
            } else {
                0
            }
        })
        .sum()
}

/// Trust a project root, appending it to `skills.trusted_project_dirs`.
pub fn trust(profile: &Path, explicit: Option<&str>) -> Result<()> {
    let root = project_root(explicit)?;
    let text = crate::profiles::read_config(profile)?;
    let mut trusted = trusted_dirs(&text);
    if trusted.iter().any(|entry| same(entry, &root)) {
        println!("Already trusted: {}", root.display());
    } else {
        trusted.push(root.display().to_string());
        let updated = doc::set_text(&text, "skills.trusted_project_dirs", &json!(trusted), false)
            .context("write skills.trusted_project_dirs")?;
        crate::config_cmd::write_config(profile, &updated)?;
        println!("Trusted: {}", root.display());
    }
    let count = count_project_skills(&root);
    if count > 0 {
        println!(
            "{count} project skill(s) will load in sessions started inside this repo (they take precedence over same-named profile skills)."
        );
    }
    Ok(())
}

/// Revoke trust for a project root.
pub fn untrust(profile: &Path, explicit: Option<&str>) -> Result<()> {
    let root = project_root(explicit)?;
    let text = crate::profiles::read_config(profile)?;
    let trusted = trusted_dirs(&text);
    let kept = trusted
        .iter()
        .filter(|entry| !same(entry, &root))
        .cloned()
        .collect::<Vec<_>>();
    if kept.len() == trusted.len() {
        println!("{} was not trusted.", root.display());
        return Ok(());
    }
    let updated = doc::set_text(&text, "skills.trusted_project_dirs", &json!(kept), false)
        .context("write skills.trusted_project_dirs")?;
    crate::config_cmd::write_config(profile, &updated)?;
    println!("Untrusted: {}", root.display());
    println!("Project skills from this repo will no longer load.");
    Ok(())
}

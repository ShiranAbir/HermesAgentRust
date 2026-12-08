//! `hermes sessions retitle-skills` — repair titles auto-generated from a `/skill` body.
//!
//! Ports the local slice of upstream `hermes_cli/sessions_cmd.py::_cmd_retitle_skills`: scan
//! sessions whose user message carries a skill scaffold, recover what the user typed, derive a
//! title from it and optionally write it back. Upstream's auxiliary-model title generator is not
//! ported; the deterministic first-line title is the port's fallback.

use std::path::Path;

use anyhow::{Context, Result};
use hermes_contracts::SessionId;
use hermes_sqlite::SqliteSession;

const TITLE_MAX: usize = 60;

fn truncate_chars(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    let mut truncated = text.chars().take(max.saturating_sub(1)).collect::<String>();
    truncated.push('\u{2026}');
    truncated
}

/// Drop leading slash-command tokens and collapse the first typed line into a title.
fn derive_title(typed: &str) -> String {
    let mut rest = typed.trim();
    while rest.starts_with('/') {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        rest = rest[end..].trim_start();
    }
    let line = rest
        .lines()
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    truncate_chars(&line, TITLE_MAX)
}

pub async fn run(root: &Path, apply: bool, limit: u32) -> Result<bool> {
    let candidates = hermes_sqlite::skill_scaffolded_sessions(root, limit)
        .map_err(anyhow::Error::from_boxed)
        .context("scan skill-scaffolded sessions")?;
    if candidates.is_empty() {
        println!("No sessions were titled from a /skill invocation.");
        return Ok(true);
    }
    let mode = if apply {
        ""
    } else {
        " (dry run \u{2014} pass --apply to write)"
    };
    println!(
        "{} session(s) opened with a /skill{mode}:",
        candidates.len()
    );
    let mut changed = 0;
    for candidate in candidates {
        let typed = hermes_runtime::compaction::typed_user_text(&candidate.content);
        let title = derive_title(&typed);
        if title.is_empty() || !title.chars().next().is_some_and(char::is_alphanumeric) {
            println!(
                "  {}\n    kept {:?} \u{2014} got {title:?}",
                candidate.session_id,
                candidate.title.as_deref().unwrap_or("")
            );
            continue;
        }
        if candidate.title.as_deref() == Some(title.as_str()) {
            continue;
        }
        println!(
            "  {}\n    {:?}\n    \u{2192} {title:?}",
            candidate.session_id,
            candidate.title.as_deref().unwrap_or("")
        );
        changed += 1;
        if !apply {
            continue;
        }
        let id: SessionId = candidate.session_id.parse().context("parse session id")?;
        let session = SqliteSession::open(root.to_path_buf(), id.clone(), true)
            .await
            .map_err(anyhow::Error::from_boxed)
            .context("open session")?;
        let mut deduped = title.clone();
        let mut stored = false;
        for generation in 0..10 {
            let candidate_title = if generation == 0 {
                title.clone()
            } else {
                format!("{title} #{}", generation + 1)
            };
            match session.set_title(candidate_title.clone()).await {
                Ok(None) => {
                    deduped = candidate_title;
                    stored = true;
                    break;
                }
                Ok(Some(_)) => continue,
                Err(error) => {
                    println!("    skipped: {error}");
                    break;
                }
            }
        }
        if !stored {
            println!("    skipped: title is already taken");
            changed -= 1;
        } else if deduped != title {
            println!("    (renamed to {deduped:?} \u{2014} title was taken)");
        }
    }
    if changed == 0 {
        println!("  every title already reflects the user's request.");
    } else if apply {
        println!("\u{2713} Re-titled {changed} session(s).");
    }
    Ok(true)
}

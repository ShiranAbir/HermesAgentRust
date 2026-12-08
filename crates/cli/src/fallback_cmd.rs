//! `hermes fallback` — inspect the fallback provider chain.
//!
//! Ports the read-only slice of upstream `hermes_cli/fallback_cmd.py`: list the normalized
//! `fallback_providers` chain (merging the legacy `fallback_model` key) and check that each entry
//! names a registered provider and has its credential variable configured. The interactive
//! add/remove picker and the runtime fallback chain remain gaps.

use std::path::Path;

use anyhow::{Context, Result};
use hermes_config::credentials::ProfileEnv;
use hermes_config::document as doc;
use hermes_providers::registry::route_profile;
use hermes_tools::profile_config::read_config;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    provider: String,
    model: String,
    base_url: Option<String>,
}

/// Normalize one fallback entry: trim provider/model, collapse the base URL.
fn parse_entry(item: &Value) -> Option<Entry> {
    let provider = item.get("provider")?.as_str()?.trim().to_owned();
    let model = item.get("model")?.as_str()?.trim().to_owned();
    if provider.is_empty() || model.is_empty() {
        return None;
    }
    Some(Entry {
        provider,
        model,
        base_url: item
            .get("base_url")
            .and_then(Value::as_str)
            .map(|value| value.trim().trim_end_matches('/'))
            .filter(|value| !value.is_empty())
            .map(str::to_owned),
    })
}

/// The effective chain: `fallback_providers` then legacy `fallback_model`, deduplicated by route.
/// Each item keeps its extra keys (`api_mode`, inline keys) for rewriting.
fn chain(config: &Value) -> Vec<(Value, Entry)> {
    let mut chain = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for key in ["fallback_providers", "fallback_model"] {
        let Some(raw) = doc::get_path(config, key).ok().flatten() else {
            continue;
        };
        let items = match raw {
            Value::Array(items) => items.clone(),
            Value::Object(_) => vec![raw.clone()],
            _ => Vec::new(),
        };
        for item in items {
            let Some(entry) = parse_entry(&item) else {
                continue;
            };
            let identity = (
                entry.provider.to_lowercase(),
                entry.model.to_lowercase(),
                entry.base_url.clone().unwrap_or_default().to_lowercase(),
            );
            if !seen.insert(identity) {
                continue;
            }
            let mut normalized = item;
            if let Value::Object(map) = &mut normalized {
                map.insert("provider".to_owned(), Value::String(entry.provider.clone()));
                map.insert("model".to_owned(), Value::String(entry.model.clone()));
                match &entry.base_url {
                    Some(base) => {
                        map.insert("base_url".to_owned(), Value::String(base.clone()));
                    }
                    None => {
                        map.remove("base_url");
                    }
                }
            }
            chain.push((normalized, entry));
        }
    }
    chain
}

fn entries(config: &Value) -> Vec<Entry> {
    chain(config).into_iter().map(|(_, entry)| entry).collect()
}

fn describe(entry: &Entry) -> String {
    let mut text = format!("{}  (via {})", entry.model, entry.provider);
    if let Some(base) = &entry.base_url {
        text.push_str(&format!("  [{base}]"));
    }
    text
}

/// Print the chain, or check each entry's provider registration and credential.
pub fn run(root: &Path, check: bool, json: bool) -> Result<bool> {
    let source = read_config(root)?;
    let config = doc::merged_config(&source).context("parse profile config")?;
    let entries = entries(&config);
    if entries.is_empty() && !(check && json) {
        println!("No fallback providers configured.");
        return Ok(true);
    }
    let env = ProfileEnv::load(root);
    if !check {
        println!("Fallback providers ({} entries):", entries.len());
        for (index, entry) in entries.iter().enumerate() {
            println!("  {}. {}", index + 1, describe(entry));
        }
        return Ok(true);
    }

    let mut results = Vec::new();
    let mut ok = true;
    for (index, (item, entry)) in chain(&config).iter().enumerate() {
        let profile = route_profile(&entry.provider);
        let inline = item
            .get("api_key")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|key| !key.is_empty());
        let key_env = item
            .get("key_env")
            .or_else(|| item.get("api_key_env"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty());
        let configured = inline.is_some()
            || key_env
                .map(|name| {
                    env.resolve(name, |name| std::env::var(name).ok())
                        .is_some_and(|value| !value.trim().is_empty())
                })
                .unwrap_or(false)
            || profile.is_some_and(|profile| {
                if !hermes_providers::registry::requires_credential(profile) {
                    return true;
                }
                let mut variables = vec![profile.key_env];
                variables.extend(
                    hermes_providers::registry::credential_envs(profile)
                        .iter()
                        .copied(),
                );
                variables.iter().any(|name| {
                    env.resolve(name, |name| std::env::var(name).ok())
                        .is_some_and(|value| !value.trim().is_empty())
                })
            });
        let (ready, status) = match (profile, configured) {
            (Some(_), true) => (true, "ready"),
            (Some(_), false) => {
                ok = false;
                (false, "auth")
            }
            (None, _) => {
                ok = false;
                (false, "config")
            }
        };
        results.push(serde_json::json!({
            "provider": entry.provider,
            "model": entry.model,
            "base_url": entry.base_url.clone().unwrap_or_default(),
            "configured": profile.is_some(),
            "auth_ready": configured,
            "inference_ready": serde_json::Value::Null,
            "ready": ready,
            "status": status,
        }));
        if !json {
            match (profile, configured) {
                (Some(_), true) => println!("  {}. ✓ {}", index + 1, describe(entry)),
                (Some(profile), false) => println!(
                    "  {}. ✗ {}  (missing {})",
                    index + 1,
                    describe(entry),
                    profile.key_env
                ),
                (None, _) => println!("  {}. ✗ {}  (unknown provider)", index + 1, describe(entry)),
            }
        }
    }
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "profile": crate::dump_cmd::profile_name(root),
                "live": false,
                "ready": ok,
                "checked_at": chrono::Utc::now().to_rfc3339(),
                "results": results,
            }))?
        );
        return Ok(ok);
    }
    println!("Fallback providers ({} entries):", entries.len());
    if ok {
        println!("All fallback entries are usable.");
    } else {
        println!("Some fallback entries are not usable.");
    }
    Ok(ok)
}
/// Remove the fallback chain keys from config.yaml, preserving unrelated top-level blocks.
pub fn clear(root: &Path, yes: bool) -> Result<()> {
    let source = read_config(root)?;
    let config = doc::merged_config(&source).context("parse profile config")?;
    let chain = entries(&config);
    if chain.is_empty() {
        println!("No fallback providers configured.");
        return Ok(());
    }
    println!();
    println!("Current fallback chain:");
    for (index, entry) in chain.iter().enumerate() {
        println!("  {}. {}", index + 1, describe(entry));
    }
    if !yes {
        use std::io::Write;
        print!("  Clear all entries? [y/N]: ");
        std::io::stdout().flush()?;
        let mut answer = String::new();
        match std::io::stdin().read_line(&mut answer) {
            Ok(0) | Err(_) => {
                println!("  Cancelled \u{2014} no change.");
                return Ok(());
            }
            Ok(_) => {}
        }
        if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
            println!("  Cancelled \u{2014} no change.");
            return Ok(());
        }
    }
    let mut lines = source.lines().map(str::to_owned).collect::<Vec<_>>();
    let mut removed = false;
    let mut index = 0;
    while index < lines.len() {
        let line = &lines[index];
        if line.starts_with("fallback_providers:") || line.starts_with("fallback_model:") {
            removed = true;
            let start = index;
            index += 1;
            while index < lines.len() {
                let candidate = &lines[index];
                if !candidate.trim().is_empty()
                    && !candidate.starts_with(' ')
                    && !candidate.starts_with('\t')
                    && !candidate.starts_with('-')
                    && !candidate.trim_start().starts_with('#')
                {
                    break;
                }
                index += 1;
            }
            lines.drain(start..index);
            index = start;
            continue;
        }
        index += 1;
    }
    if !removed {
        println!("No fallback providers configured.");
        return Ok(());
    }
    let mut temporary = tempfile::NamedTempFile::new_in(root)?;
    std::io::Write::write_all(&mut temporary, lines.join("\n").as_bytes())?;
    if !lines.is_empty() {
        std::io::Write::write_all(&mut temporary, b"\n")?;
    }
    temporary
        .persist(root.join("config.yaml"))
        .context("write config.yaml")?;
    println!("Cleared the fallback chain.");
    Ok(())
}

/// Pick one fallback entry from a numbered menu and remove it, folding any legacy entry into
/// `fallback_providers`. Mirrors upstream's curses menu's text fallback (Enter keeps default 1).
pub fn remove(root: &Path) -> Result<()> {
    use std::io::Write;

    let source = read_config(root)?;
    let config = doc::merged_config(&source).context("parse profile config")?;
    let mut chain = chain(&config);
    if chain.is_empty() {
        println!("  No fallback providers configured \u{2014} nothing to remove.");
        return Ok(());
    }

    println!();
    println!("  Select a fallback to remove:");
    println!("  Select by number, Enter to confirm.");
    println!();
    for (index, (_, entry)) in chain.iter().enumerate() {
        println!("  (\u{25cb}) {:>2}. {}", index + 1, describe(entry));
    }
    println!("  (\u{25cb}) {:>2}. Cancel", chain.len() + 1);
    println!();
    print!("  Choice [default 1]: ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    match std::io::stdin().read_line(&mut answer) {
        Ok(0) | Err(_) => {
            println!("\n  Cancelled \u{2014} no change.");
            return Ok(());
        }
        Ok(_) => {}
    }
    let trimmed = answer.trim();
    let mut choice = 0;
    if !trimmed.is_empty() {
        let Ok(number) = trimmed.parse::<usize>() else {
            println!("\n  Cancelled \u{2014} no change.");
            return Ok(());
        };
        if number == chain.len() + 1 {
            println!("\n  Cancelled \u{2014} no change.");
            return Ok(());
        }
        if number >= 1 && number <= chain.len() {
            choice = number - 1;
        }
    }

    let (_, removed) = chain.remove(choice);
    let remaining = chain.into_iter().map(|(item, _)| item).collect::<Vec<_>>();
    let mut updated = doc::set_text(
        &source,
        "fallback_providers",
        &Value::Array(remaining.clone()),
        false,
    )
    .context("write the fallback chain")?;
    if let Some(next) = doc::unset_text(&updated, "fallback_model")? {
        updated = next;
    }
    let mut temporary = tempfile::NamedTempFile::new_in(root)?;
    std::io::Write::write_all(&mut temporary, updated.as_bytes())?;
    temporary
        .persist(root.join("config.yaml"))
        .context("write config.yaml")?;

    println!("\n  Removed fallback: {}", describe(&removed));
    if remaining.is_empty() {
        println!("  Fallback chain is now empty.");
    } else {
        println!(
            "  Chain is now {} {} long.",
            remaining.len(),
            if remaining.len() == 1 {
                "entry"
            } else {
                "entries"
            }
        );
    }
    Ok(())
}

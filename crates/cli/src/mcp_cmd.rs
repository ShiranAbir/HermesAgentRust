//! `hermes mcp add|remove` — edit the profile's `mcp_servers:` config block.
//!
//! Ports the config-only slice of upstream `hermes mcp add/remove`: write a URL or stdio entry
//! and remove one by name while preserving the rest of config.yaml. Connection probes, tool
//! discovery/selection, auth/OAuth, presets and environment assignments remain gaps.

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use hermes_config::document as doc;
use serde_json::json;

fn validate_name(name: &str) -> Result<()> {
    ensure!(!name.trim().is_empty(), "a server name is required");
    ensure!(
        name.chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-')),
        "server name '{name}' may only contain letters, digits, '_' and '-'"
    );
    Ok(())
}

fn existing(text: &str, name: &str) -> Result<bool> {
    let config = doc::parse_document(text).context("parse profile config")?;
    Ok(doc::get_path(&config, &format!("mcp_servers.{name}"))?
        .is_some_and(|value| !value.is_null()))
}

/// Add or replace one server entry without probing it.
#[allow(clippy::too_many_arguments)]
pub fn add(
    root: &Path,
    name: &str,
    url: Option<&str>,
    command: Option<&str>,
    args: &[String],
    env: &[String],
    auth: Option<&str>,
    token: Option<&str>,
    connect_timeout: Option<f64>,
) -> Result<()> {
    validate_name(name)?;
    match (url, command) {
        (Some(_), Some(_)) => bail!("use exactly one of --url or --command"),
        (None, None) => bail!("must specify --url <endpoint> or --command <cmd>"),
        _ => {}
    }
    let entry = if let Some(url) = url {
        let url = url.trim();
        ensure!(
            url.starts_with("http://") || url.starts_with("https://"),
            "--url must be an http:// or https:// endpoint"
        );
        ensure!(args.is_empty(), "--args is only supported with --command");
        ensure!(env.is_empty(), "--env is only supported with --command");
        let mut entry = json!({"url": url, "enabled": true});
        if let Some(auth) = auth {
            entry["auth"] = json!(auth);
        }
        if let Some(timeout) = connect_timeout {
            ensure!(timeout > 0.0, "--connect-timeout must be positive");
            entry["connect_timeout"] = json!(timeout);
        }
        entry
    } else {
        let command = command.unwrap_or_default().trim();
        ensure!(!command.is_empty(), "--command must not be empty");
        let mut entry = json!({"command": command, "enabled": true});
        if !args.is_empty() {
            entry["args"] = json!(args);
        }
        if let Some(auth) = auth {
            entry["auth"] = json!(auth);
        }
        if let Some(timeout) = connect_timeout {
            ensure!(timeout > 0.0, "--connect-timeout must be positive");
            entry["connect_timeout"] = json!(timeout);
        }
        if !env.is_empty() {
            let mut assignments = serde_json::Map::new();
            for assignment in env {
                let (key, value) = assignment
                    .split_once('=')
                    .with_context(|| format!("--env expects KEY=VALUE, got {assignment:?}"))?;
                ensure!(!key.trim().is_empty(), "--env key must not be empty");
                assignments.insert(key.trim().to_owned(), json!(value));
            }
            entry["env"] = serde_json::Value::Object(assignments);
        }
        entry
    };
    if auth == Some("header") {
        let token = token
            .map(str::trim)
            .filter(|token| !token.is_empty())
            .context("--auth header requires --token")?;
        let mut entry = entry;
        entry["headers"] = json!({"Authorization": format!("Bearer {token}")});
        let issues = crate::mcp_security::entry_issues(&entry);
        ensure!(
            issues.is_empty(),
            "refusing suspicious MCP server '{name}': {}",
            issues.join("; ")
        );
        let text = crate::profiles::read_config(root)?;
        ensure!(
            !existing(&text, name)?,
            "MCP server '{name}' already exists; remove it first or choose another name"
        );
        let updated = doc::set_text(&text, &format!("mcp_servers.{name}"), &entry, false)
            .context("write the MCP server entry")?;
        crate::config_cmd::write_config(root, &updated)?;
        println!("Saved '{name}' to config.yaml.");
        println!("  Connection probing and tool discovery are not ported.");
        return Ok(());
    }
    let issues = crate::mcp_security::entry_issues(&entry);
    ensure!(
        issues.is_empty(),
        "refusing suspicious MCP server '{name}': {}",
        issues.join("; ")
    );
    let text = crate::profiles::read_config(root)?;
    ensure!(
        !existing(&text, name)?,
        "MCP server '{name}' already exists; remove it first or choose another name"
    );
    let updated = doc::set_text(&text, &format!("mcp_servers.{name}"), &entry, false)
        .context("write the MCP server entry")?;
    crate::config_cmd::write_config(root, &updated)?;
    println!("Saved '{name}' to config.yaml.");
    println!("  Connection probing and tool discovery are not ported.");
    Ok(())
}

/// Remove one server entry by exact name.
pub fn remove(root: &Path, name: &str, yes: bool) -> Result<()> {
    ensure!(!name.trim().is_empty(), "a server name is required");
    let text = crate::profiles::read_config(root)?;
    ensure!(
        existing(&text, name)?,
        "no MCP server named '{name}' is configured"
    );
    if !yes {
        print!("Remove MCP server '{name}'? [y/N] ");
        use std::io::Write;
        std::io::stdout().flush()?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
            println!("Aborted.");
            return Ok(());
        }
    }
    let updated = doc::unset_text(&text, &format!("mcp_servers.{name}"))
        .context("remove the MCP server entry")?
        .context("MCP server entry was not found")?;
    crate::config_cmd::write_config(root, &updated)?;
    println!("Removed '{name}' from config.yaml.");
    Ok(())
}

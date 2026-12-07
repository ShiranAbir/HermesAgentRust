//! `hermes tools` — list and configure the enabled toolsets per platform.
//!
//! Mirrors the pinned upstream `hermes_cli/subcommands/tools.py` list/enable/disable paths
//! (`hermes_cli/tools_config_mcp.py::tools_disable_enable_command`). The interactive
//! configuration UI and `post-setup` hooks remain unported; the port only knows the toolsets
//! its registry implements.

use std::path::Path;

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use hermes_config::document as doc;
use hermes_tools::registry::{Toolset, toolset_names};
use serde_json::Value;

use crate::profiles::read_config;

#[derive(Subcommand)]
pub enum ToolsAction {
    /// Show all toolsets and their enabled/disabled status for a platform.
    List {
        /// Platform to show (default: cli).
        #[arg(long, default_value = "cli")]
        platform: String,
    },
    /// Enable toolsets for a platform.
    Enable {
        /// Toolset name(s).
        #[arg(required = true)]
        names: Vec<String>,
        /// Platform to apply to (default: cli).
        #[arg(long, default_value = "cli")]
        platform: String,
    },
    /// Disable toolsets for a platform.
    Disable {
        /// Toolset name(s).
        #[arg(required = true)]
        names: Vec<String>,
        /// Platform to apply to (default: cli).
        #[arg(long, default_value = "cli")]
        platform: String,
    },
    /// Run a provider's post-setup install hook.
    PostSetup {
        /// Post-setup hook key (e.g. chromium, cua_driver, kittentts).
        key: String,
    },
}

pub fn run(root: &Path, action: Option<ToolsAction>, summary: bool) -> Result<()> {
    let had_action = action.is_some();
    match action {
        None => summary_report(root),
        Some(ToolsAction::List { platform }) => list(root, &platform),
        Some(ToolsAction::Enable { names, platform }) => change(root, &platform, &names, true),
        Some(ToolsAction::Disable { names, platform }) => change(root, &platform, &names, false),
        Some(ToolsAction::PostSetup { key }) => {
            bail!(
                "`hermes tools post-setup {key}` is not ported yet: it needs the provider install hooks."
            )
        }
    }?;
    if summary && had_action {
        summary_report(root)?;
    }
    Ok(())
}

fn list(root: &Path, platform: &str) -> Result<()> {
    let raw = read_config(root)?;
    let enabled = enabled_toolsets(&raw, platform)?;
    println!("Built-in toolsets ({platform}):");
    for toolset in hermes_tools::registry::TOOLSETS {
        let status = if enabled.contains(&toolset.name().to_owned()) {
            "\u{2713} enabled"
        } else {
            "\u{2717} disabled"
        };
        println!("  {status}  {}  {}", toolset.name(), label(*toolset));
    }
    Ok(())
}

fn label(toolset: Toolset) -> &'static str {
    match toolset.name() {
        "todo" => "Task list",
        "clarify" => "Clarifying questions",
        "file" => "Workspace file reads, writes and patches",
        "terminal" => "Local terminal and background processes",
        "memory" => "Persistent memory",
        "web" => "Web search and extraction",
        "skills" => "Skills list, view and manage",
        _ => "",
    }
}

fn summary_report(root: &Path) -> Result<()> {
    println!("\n\u{2634} Hermes Tool Configuration");
    println!("  Enable or disable toolsets per platform.\n");
    let raw = read_config(root)?;
    let mut platforms = vec!["cli".to_owned(), "api_server".to_owned()];
    let parsed = doc::parse_document(&raw)?;
    if let Some(Value::Object(map)) = doc::get_path(&parsed, "platform_toolsets")? {
        for key in map.keys() {
            if !platforms.contains(key) {
                platforms.push(key.clone());
            }
        }
    }
    for platform in platforms {
        let enabled = enabled_toolsets(&raw, &platform)?;
        let names: Vec<&str> = enabled.iter().map(String::as_str).collect();
        println!(
            "  {platform:<12} {}",
            if names.is_empty() {
                "(none)".to_owned()
            } else {
                names.join(", ")
            }
        );
    }
    println!(
        "\n  Interactive tool configuration is not ported yet; use `hermes tools list|enable|disable`."
    );
    Ok(())
}

fn change(root: &Path, platform: &str, names: &[String], enable: bool) -> Result<()> {
    let known: Vec<&str> = toolset_names().collect();
    let unknown: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|name| !known.contains(name))
        .collect();
    if !unknown.is_empty() {
        bail!(
            "Unknown toolset '{}'. Valid: {}",
            unknown[0],
            known.join(", ")
        );
    }
    let raw = read_config(root)?;
    let mut enabled = enabled_toolsets(&raw, platform)?;
    let mut changed = Vec::new();
    for name in names {
        let present = enabled.contains(name);
        if enable && !present {
            enabled.push(name.clone());
            changed.push(name.clone());
        } else if !enable && present {
            enabled.retain(|entry| entry != name);
            changed.push(name.clone());
        }
    }
    if changed.is_empty() {
        println!(
            "Nothing changed: {} already {} for {platform}.",
            names.join(", "),
            if enable { "enabled" } else { "disabled" }
        );
        return Ok(());
    }
    let list = Value::Array(
        enabled
            .iter()
            .map(|name| Value::String(name.clone()))
            .collect(),
    );
    let updated = doc::set_text(&raw, &format!("platform_toolsets.{platform}"), &list, false)
        .context("write platform_toolsets")?;
    crate::config_cmd::write_config(root, &updated)?;
    println!(
        "{}: {}",
        if enable { "Enabled" } else { "Disabled" },
        changed.join(", ")
    );
    Ok(())
}

/// The toolsets a platform currently offers. An explicit `platform_toolsets.<platform>` list
/// wins; otherwise the port's CLI defaults apply for `cli` and every registry toolset for
/// other platforms.
fn enabled_toolsets(raw: &str, platform: &str) -> Result<Vec<String>> {
    if let Some(list) = hermes_config::toolsets::platform_toolsets(raw, platform)
        .context("read platform_toolsets")?
    {
        return Ok(list);
    }
    if platform == "cli" {
        return Ok(hermes_tools::cli_default_toolsets(raw)
            .context("read selected profile toolsets")?
            .into_iter()
            .map(|toolset| toolset.name().to_owned())
            .collect());
    }
    Ok(toolset_names().map(str::to_owned).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_cli_toolsets_match_the_registry_defaults() {
        let enabled = enabled_toolsets("", "cli").unwrap();
        assert_eq!(enabled, ["todo", "clarify", "memory", "skills"]);
    }

    #[test]
    fn explicit_platform_lists_win() {
        let raw = "platform_toolsets:\n  api_server: [todo, file]\n";
        assert_eq!(
            enabled_toolsets(raw, "api_server").unwrap(),
            ["todo", "file"]
        );
    }
}

//! `hermes memory` — built-in memory status, external-provider off, and reset.
//!
//! Ports the built-in slice of upstream `hermes_cli/main_agent_cmds.py::cmd_memory`:
//! `status` for MEMORY.md/USER.md settings, `off` for clearing `memory.provider`, and
//! `reset` for erasing the built-in stores with a confirmation gate. External provider setup
//! and plugin details remain gaps.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};
use hermes_config::document as doc;
use hermes_config::memory::MemoryConfig;
use hermes_tools::profile_config::{read_config, set_config_value};
use hermes_tools::{Toolset, cli_default_toolsets};

const MEMORY_FILE: &str = "MEMORY.md";
const USER_FILE: &str = "USER.md";

fn mark(enabled: bool) -> &'static str {
    if enabled {
        "enabled ✓"
    } else {
        "disabled ✗"
    }
}

fn comma(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(character);
    }
    out
}

/// Show the built-in memory settings and the configured external provider.
pub fn status(root: &Path) -> Result<()> {
    let source = read_config(root)?;
    let config = MemoryConfig::parse(&source).context("parse memory settings")?;
    let provider = doc::merged_config(&source)
        .ok()
        .and_then(|config| {
            doc::get_path(&config, "memory.provider")
                .ok()
                .flatten()
                .and_then(|value| value.as_str().map(str::to_owned))
        })
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "(none — built-in only)".to_owned());
    let toolset_enabled = cli_default_toolsets(&source)
        .context("read CLI toolsets")?
        .contains(&Toolset::MEMORY);
    let tool_enabled = toolset_enabled && (config.memory_enabled || config.user_profile_enabled);

    println!("\nMemory status\n{}", "─".repeat(40));
    println!("  Built-in (MEMORY.md / USER.md):");
    println!("    Memory injection:   {}", mark(config.memory_enabled));
    println!(
        "    User profile:       {}",
        mark(config.user_profile_enabled)
    );
    println!("    Memory tool:        {}", mark(tool_enabled));
    println!("  Provider:  {provider}");
    println!();
    Ok(())
}

/// Disable the external memory provider; built-in memory stays active.
pub fn off(root: &Path) -> Result<()> {
    set_config_value(root, "memory", "provider", "\"\"")?;
    println!("\n  ✓ Memory provider: built-in only");
    println!("  Saved to config.yaml\n");
    Ok(())
}

/// Erase built-in memory files, after listing them and confirming.
pub fn reset(root: &Path, assume_yes: bool, target: &str) -> Result<()> {
    let memories = root.join("memories");
    let mut wanted: Vec<(&str, &str)> = Vec::new();
    if target == "all" || target == "memory" {
        wanted.push((MEMORY_FILE, "agent notes"));
    }
    if target == "all" || target == "user" {
        wanted.push((USER_FILE, "user profile"));
    }
    let mut existing: Vec<(&str, &str, u64)> = Vec::new();
    for (file, description) in wanted {
        let path = memories.join(file);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_file() => {
                existing.push((file, description, metadata.len()));
            }
            Ok(_) => bail!("memory file {file} is not a regular file"),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("inspect memory file"),
        }
    }
    if existing.is_empty() {
        println!(
            "\n  Nothing to reset — no memory files found in {}/memories/\n",
            root.display()
        );
        return Ok(());
    }

    println!("\n  This will permanently erase the following memory files:");
    for (file, description, size) in &existing {
        println!("    ◆ {file} ({description}) — {} bytes", comma(*size));
    }
    if !assume_yes {
        print!("\n  Type 'yes' to confirm: ");
        io::stdout().flush()?;
        let mut answer = String::new();
        if io::stdin().read_line(&mut answer).is_err() {
            println!("\n  Cancelled.\n");
            return Ok(());
        }
        if answer.trim().to_lowercase() != "yes" {
            println!("  Cancelled.\n");
            return Ok(());
        }
    }
    for (file, description, _) in &existing {
        fs::remove_file(memories.join(file)).with_context(|| format!("delete {file}"))?;
        println!("  ✓ Deleted {file} ({description})");
    }
    println!("\n  Memory reset complete. New sessions will start with a blank slate.");
    println!("  Files were in: {}/memories/\n", root.display());
    Ok(())
}

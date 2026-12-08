//! `hermes approvals test` — dry-run the approval verdict for a command.
//!
//! Ports the guard slice of upstream `hermes_cli/approvals_cmd.py`: hardline blocklist,
//! dangerous-pattern detection, the profile `command_allowlist`, and `approvals.mode: off` /
//! `HERMES_YOLO_MODE` bypass. User deny rules, the normalized-command trace and env-type
//! isolation remain gaps.

use std::path::Path;

use anyhow::{Context, Result};
use hermes_config::approval::{ApprovalMode, ApprovalPolicy, parse_command_allowlist};
use hermes_tools::profile_config::read_config;
use hermes_tools::terminal::{allowlist, guard};
use serde_json::json;

pub enum Verdict {
    Allow(String),
    Ask(String),
    Deny(String),
}

/// Evaluate a command without executing, prompting or persisting anything.
pub fn test(root: &Path, command: &str, json_output: bool) -> Result<Verdict> {
    let source = read_config(root)?;
    let policy = ApprovalPolicy::parse(&source).context("parse approval policy")?;
    let rules = parse_command_allowlist(&source).context("parse command allowlist")?;
    let verdict = if let Some(reason) = guard::hardline(command) {
        Verdict::Deny(format!("hardline blocklist: {reason}"))
    } else if let Some(entry) = allowlist::allowlist_entry(command, &rules) {
        Verdict::Allow(format!("command_allowlist entry: {entry}"))
    } else if policy.mode == ApprovalMode::Off || yolo_enabled(root) {
        Verdict::Allow("approvals disabled or /yolo active".to_owned())
    } else {
        let flagged = guard::dangerous(command);
        if flagged.is_empty() {
            Verdict::Allow("no dangerous pattern".to_owned())
        } else {
            Verdict::Ask(format!("dangerous command: {}", flagged.join(", ")))
        }
    };

    let (label, code) = match &verdict {
        Verdict::Allow(_) => ("allow", 0),
        Verdict::Ask(_) => ("ask-approval", 2),
        Verdict::Deny(_) => ("deny", 3),
    };
    let reason = match &verdict {
        Verdict::Allow(reason) | Verdict::Ask(reason) | Verdict::Deny(reason) => reason,
    };
    if json_output {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "command": command,
                "verdict": label,
                "exit_code": code,
                "reason": reason
            }))?
        );
    } else {
        println!("Command: {command}");
        println!("Verdict: {label}");
        println!("Reason:  {reason}");
    }
    Ok(verdict)
}

fn yolo_enabled(root: &Path) -> bool {
    hermes_config::credentials::ProfileEnv::load(root)
        .resolve("HERMES_YOLO_MODE", |name| std::env::var(name).ok())
        .is_some_and(|value| {
            matches!(
                value.trim().to_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
}

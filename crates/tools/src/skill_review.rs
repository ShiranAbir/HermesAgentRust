//! `/skills pending|approve|reject|diff|approval`: review of skill writes staged by
//! `skill_manage` under `pending/skills/<id>.json` while `skills.write_approval` is on.
//!
//! Mirrors upstream `hermes_cli/write_approval_commands.py`. An approved record replays
//! through [`SkillManage::apply_pending`], the same validated, symlink-safe write path as
//! the tool itself, with only the staging gate bypassed.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::skill_manage::SkillManage;

/// First words that route `/skills` to this review (upstream `review_words`).
pub const REVIEW_WORDS: [&str; 9] = [
    "pending", "approve", "apply", "reject", "deny", "drop", "diff", "approval", "mode",
];

fn directory(profile: &Path) -> PathBuf {
    profile.join("pending").join("skills")
}

/// Only plain file-name ids reach the filesystem, so an id cannot name another path.
fn record_path(profile: &Path, id: &str) -> Option<PathBuf> {
    let plain = !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    plain.then(|| directory(profile).join(format!("{id}.json")))
}

fn read_record(path: &Path) -> Option<Value> {
    if std::fs::symlink_metadata(path).ok()?.is_symlink() {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    value.is_object().then_some(value)
}

/// All readable records, oldest first (upstream `list_pending`).
fn list(profile: &Path) -> Vec<Value> {
    let Ok(entries) = std::fs::read_dir(directory(profile)) else {
        return Vec::new();
    };
    let mut records: Vec<(f64, String, Value)> = entries
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "json"))
        .filter_map(|entry| {
            let record = read_record(&entry.path())?;
            let created = record
                .get("created_at")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            Some((
                created,
                entry.file_name().to_string_lossy().into_owned(),
                record,
            ))
        })
        .collect();
    records.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    records.into_iter().map(|(_, _, record)| record).collect()
}

fn get(profile: &Path, id: &str) -> Option<Value> {
    read_record(&record_path(profile, id)?)
}

fn discard(profile: &Path, id: &str) -> bool {
    record_path(profile, id).is_some_and(|path| std::fs::remove_file(path).is_ok())
}

fn text<'a>(record: &'a Value, key: &str) -> &'a str {
    record.get(key).and_then(Value::as_str).unwrap_or("")
}

fn state(profile: &Path) -> String {
    let on = SkillManage::new(profile).write_approval_enabled();
    format!("skills.write_approval = {}", if on { "on" } else { "off" })
}

fn pending_list(profile: &Path) -> String {
    let records = list(profile);
    if records.is_empty() {
        return "No pending skills writes.".to_owned();
    }
    let mut lines = vec![format!("Pending skills writes ({}):", records.len())];
    for record in &records {
        let tag = if text(record, "origin") == "background_review" {
            " [auto]"
        } else {
            ""
        };
        lines.push(format!(
            "  {}{tag}  {}",
            text(record, "id"),
            text(record, "summary")
        ));
    }
    lines.push(String::new());
    lines.push("Apply: /skills approve <id>   Reject: /skills reject <id>".to_owned());
    lines.push("Review full diff: /skills diff <id>".to_owned());
    lines.join("\n")
}

/// Dispatch one `/skills` review subcommand; `None` when `args` is not one, so the caller
/// falls through to its other handling.
pub fn handle(profile: &Path, args: &[&str]) -> Option<String> {
    let Some(first) = args.first() else {
        return Some(format!("{}\n\n{}", state(profile), pending_list(profile)));
    };
    let rest = &args[1..];
    match first.to_lowercase().as_str() {
        "pending" => Some(pending_list(profile)),
        "approve" | "apply" => Some(approve(profile, rest)),
        "reject" | "deny" | "drop" => Some(reject(profile, rest)),
        "diff" => Some(diff(profile, rest)),
        "approval" | "mode" => Some(set_approval(profile, rest)),
        _ => None,
    }
}

const GATE_OFF: &str = "Skill write approval is off (skills.write_approval). Enable it with /skills approval on, then review staged writes here with /skills pending.";
const UNKNOWN: &str = "Unknown /skills subcommand on this platform. Use: pending, approve <id>, reject <id>, diff <id>, approval <on|off>. (Search/install are CLI-only.)";
/// Chat bubbles cannot hold a full diff (upstream `_handle_skills_command`).
const GATEWAY_DIFF_LIMIT: usize = 3000;

/// Gateway `/skills` (upstream `_handle_skills_command`): the same review, answered even when
/// the gate is off while staged writes exist (never stranded), with an unknown-subcommand
/// reply and a `diff` truncated for chat. `args` is the text after `/skills`.
pub fn handle_gateway(profile: &Path, args: &[&str]) -> String {
    let sub = args.first().map(|word| word.to_lowercase());
    let sub = sub.as_deref().unwrap_or("");
    let gate_off =
        !SkillManage::new(profile).write_approval_enabled() && !matches!(sub, "approval" | "mode");
    if gate_off && list(profile).is_empty() {
        return GATE_OFF.to_owned();
    }
    let Some(out) = handle(profile, args) else {
        return UNKNOWN.to_owned();
    };
    if sub == "diff" && out.chars().count() > GATEWAY_DIFF_LIMIT {
        let id = args.get(1).copied().unwrap_or("<id>");
        let head: String = out.chars().take(GATEWAY_DIFF_LIMIT).collect();
        return format!("{head}\n… (truncated — full diff in ~/.hermes/pending/skills/{id}.json)");
    }
    out
}

const USAGE: &str = "Usage: /skills approve|reject <id>  (or 'all')";

fn approve(profile: &Path, rest: &[&str]) -> String {
    let Some(target) = rest.first() else {
        return USAGE.to_owned();
    };
    let records = list(profile);
    if records.is_empty() {
        return "No pending skills writes.".to_owned();
    }
    let targets = if target.eq_ignore_ascii_case("all") {
        records
    } else {
        match get(profile, target) {
            Some(record) => vec![record],
            None => return format!("No pending skills write with id '{target}'."),
        }
    };
    let mut applied = 0;
    let mut failed = Vec::new();
    for record in &targets {
        let id = text(record, "id");
        let payload = record.get("payload").cloned().unwrap_or(Value::Null);
        let reply = SkillManage::apply_pending_from(
            profile,
            &payload,
            text(record, "origin") == "background_review",
        );
        let result: Value = serde_json::from_str(&reply).unwrap_or(Value::Null);
        if result.get("success") == Some(&Value::Bool(true)) {
            discard(profile, id);
            applied += 1;
        } else {
            failed.push(format!("{id}: {}", text(&result, "error")));
        }
    }
    let mut out = vec![format!("Approved {applied} skills write(s).")];
    if !failed.is_empty() {
        out.push("Failed:".to_owned());
        out.extend(failed.iter().map(|line| format!("  {line}")));
    }
    out.join("\n")
}

fn reject(profile: &Path, rest: &[&str]) -> String {
    let Some(target) = rest.first() else {
        return USAGE.to_owned();
    };
    if target.eq_ignore_ascii_case("all") {
        let count = list(profile)
            .iter()
            .filter(|record| discard(profile, text(record, "id")))
            .count();
        return format!("Rejected {count} pending skills write(s).");
    }
    if discard(profile, target) {
        format!("Rejected pending skills write '{target}'.")
    } else {
        format!("No pending skills write with id '{target}'.")
    }
}

fn diff(profile: &Path, rest: &[&str]) -> String {
    let Some(target) = rest.first() else {
        return "Usage: /skills diff <id>".to_owned();
    };
    let Some(record) = get(profile, target) else {
        return format!("No pending skill write with id '{target}'.");
    };
    format!(
        "# Pending skill write {}: {}\n\n{}",
        text(&record, "id"),
        text(&record, "summary"),
        SkillManage::new(profile).pending_diff(&record)
    )
}

fn set_approval(profile: &Path, rest: &[&str]) -> String {
    let Some(arg) = rest.first() else {
        return format!("{}\nSet with: /skills approval <on|off>", state(profile));
    };
    let arg = arg.trim().to_lowercase();
    let enabled = match arg.as_str() {
        "on" | "true" | "yes" | "1" | "enable" | "enabled" => true,
        "off" | "false" | "no" | "0" | "disable" | "disabled" => false,
        _ => return format!("Invalid value '{arg}'. Use: on or off."),
    };
    let saved = crate::profile_config::set_config_value(
        profile,
        "skills",
        "write_approval",
        if enabled { "true" } else { "false" },
    )
    .map_err(|error| format!("{error:#}"))
    .and_then(|()| {
        // Verify-after-write: the live gate must now read the requested value.
        if SkillManage::new(profile).write_approval_enabled() == enabled {
            Ok(())
        } else {
            Err("the saved value did not take effect (is skills.write_approval set elsewhere in config.yaml?)".to_owned())
        }
    });
    if let Err(error) = saved {
        return format!("Failed to set skills.write_approval: {error}");
    }
    format!(
        "skills.write_approval set to '{}'.",
        if enabled { "on" } else { "off" }
    )
}

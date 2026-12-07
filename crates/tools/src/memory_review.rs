//! `/memory`: the write-approval review surface (`hermes_cli/write_approval_commands.py`
//! with `subsystem == "memory"`). Pending records are the files under
//! `<profile>/pending/memory/*.json`; the memory tool stages here when
//! `memory.write_approval` is on, and `/memory approve` replays the payload.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

const UNKNOWN: &str =
    "Unknown /memory subcommand. Use: pending, approve <id>, reject <id>, approval <on|off>.";

fn records(root: &Path) -> Vec<Value> {
    let Ok(dir) = fs::read_dir(root.join("pending/memory")) else {
        return Vec::new();
    };
    let mut records: Vec<Value> = dir
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
        .filter_map(|entry| fs::read(entry.path()).ok())
        .filter_map(|bytes| {
            let text = String::from_utf8_lossy(&bytes);
            serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).ok()
        })
        .filter(Value::is_object)
        .collect();
    records.sort_by(|a, b| {
        let at = |value: &Value| value["created_at"].as_f64().unwrap_or(0.0);
        at(a).total_cmp(&at(b))
    });
    records
}

/// A record id usable as a file stem; ids with separators never name a file.
fn path_for(root: &Path, id: &str) -> Option<PathBuf> {
    let safe = !id.is_empty() && !id.contains(['/', '\\', '\0']) && id != "." && id != "..";
    safe.then(|| root.join("pending/memory").join(format!("{id}.json")))
}

fn discard(root: &Path, id: &str) -> bool {
    path_for(root, id).is_some_and(|path| path.is_file() && fs::remove_file(path).is_ok())
}

fn state(enabled: bool) -> String {
    format!(
        "memory.write_approval = {}",
        if enabled { "on" } else { "off" }
    )
}

fn text(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

fn pending_list(root: &Path) -> String {
    let records = records(root);
    if records.is_empty() {
        return "No pending memory writes.".into();
    }
    let mut lines = vec![format!("Pending memory writes ({}):", records.len())];
    for record in &records {
        let auto = record["origin"].as_str() == Some("background_review");
        lines.push(format!(
            "  {}{}  {}",
            text(&record["id"]),
            if auto { " [auto]" } else { "" },
            record["summary"].as_str().unwrap_or("")
        ));
        for line in matched_entries(&record["payload"]) {
            lines.push(format!("      {line}"));
        }
    }
    lines.push(String::new());
    lines.push("Apply: /memory approve <id>   Reject: /memory reject <id>".into());
    lines.join("\n")
}

/// The full entry each staged replace/remove is pinned to (`_matched_entries`).
fn matched_entries(payload: &Value) -> Vec<String> {
    let ops: Vec<&Value> = if payload["action"] == "batch" {
        payload["operations"]
            .as_array()
            .map(|ops| ops.iter().collect())
            .unwrap_or_default()
    } else {
        vec![payload]
    };
    ops.into_iter()
        .filter(|op| matches!(op["action"].as_str(), Some("replace" | "remove" | "patch")))
        .map(
            |op| match op["matched_entry"].as_str().filter(|e| !e.is_empty()) {
                Some(entry) => format!("{}s entry: {entry}", text(&op["action"])),
                None => format!(
                    "{}: unpinned legacy target \u{2014} reject and recreate before approving",
                    text(&op["action"])
                ),
            },
        )
        .collect()
}

fn usage() -> String {
    "Usage: /memory approve|reject <id>  (or 'all')".into()
}

fn approve(root: &Path, rest: &[&str]) -> String {
    let Some(target) = rest.first() else {
        return usage();
    };
    let records = records(root);
    if records.is_empty() {
        return "No pending memory writes.".into();
    }
    let targets: Vec<&Value> = if target.eq_ignore_ascii_case("all") {
        records.iter().collect()
    } else {
        match records.iter().find(|record| text(&record["id"]) == *target) {
            Some(record) => vec![record],
            None => return format!("No pending memory write with id '{target}'."),
        }
    };
    let config = crate::profile_config::read_config(root)
        .ok()
        .and_then(|source| hermes_config::memory::MemoryConfig::parse(&source).ok())
        .unwrap_or_default();
    let mut store = crate::memory_tool::MemoryStore::load(root.join("memories"), config);
    let (mut applied, mut failed) = (0, Vec::new());
    for record in targets {
        let id = text(&record["id"]);
        match store.apply_pending(&record["payload"]) {
            Ok(()) => {
                discard(root, &id);
                applied += 1;
            }
            Err(error) => failed.push(format!("  {id}: {error}")),
        }
    }
    let mut out = vec![format!("Approved {applied} memory write(s).")];
    if !failed.is_empty() {
        out.push("Failed:".to_owned());
        out.extend(failed);
    }
    out.join("\n")
}

fn reject(root: &Path, rest: &[&str]) -> String {
    let Some(target) = rest.first() else {
        return usage();
    };
    if target.eq_ignore_ascii_case("all") {
        let count = records(root)
            .iter()
            .filter(|record| discard(root, &text(&record["id"])))
            .count();
        return format!("Rejected {count} pending memory write(s).");
    }
    if discard(root, target) {
        format!("Rejected pending memory write '{target}'.")
    } else {
        format!("No pending memory write with id '{target}'.")
    }
}

/// `_set_approval`, with `save` persisting the new value.
fn set_approval(enabled: bool, rest: &[&str], save: &dyn Fn(bool) -> Result<(), String>) -> String {
    let Some(arg) = rest.first() else {
        return format!("{}\nSet with: /memory approval <on|off>", state(enabled));
    };
    let arg = arg.trim().to_lowercase();
    let value = match arg.as_str() {
        "on" | "true" | "yes" | "1" | "enable" | "enabled" => true,
        "off" | "false" | "no" | "0" | "disable" | "disabled" => false,
        _ => return format!("Invalid value '{arg}'. Use: on or off."),
    };
    if let Err(error) = save(value) {
        return format!("Failed to set memory.write_approval: {error}");
    }
    format!(
        "memory.write_approval set to '{}'.",
        if value { "on" } else { "off" }
    )
}

/// `handle_pending_subcommand` for memory, with the unknown-subcommand fallback.
pub fn handle(
    root: &Path,
    enabled: bool,
    args: &[&str],
    save: &dyn Fn(bool) -> Result<(), String>,
) -> String {
    let Some(first) = args.first() else {
        return format!("{}\n\n{}", state(enabled), pending_list(root));
    };
    let rest = &args[1..];
    match first.to_lowercase().as_str() {
        "pending" => pending_list(root),
        "approve" | "apply" => approve(root, rest),
        "reject" | "deny" | "drop" => reject(root, rest),
        "approval" | "mode" => set_approval(enabled, rest, save),
        _ => UNKNOWN.into(),
    }
}

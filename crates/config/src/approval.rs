use std::io;

use saphyr::{Scalar, Yaml};

use crate::yaml::{document_for, field, scalar};
use serde::Serialize;

const DEFAULT_TIMEOUT: u64 = 300;
#[cfg(windows)]
const MAX_TIMEOUT: u64 = 4_294_966;
#[cfg(not(windows))]
const MAX_TIMEOUT: u64 = 31_536_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalMode {
    Manual,
    Smart,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnattendedMode {
    Approve,
    Deny,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ApprovalPolicy {
    pub mode: ApprovalMode,
    pub timeout: u64,
    pub cron_mode: UnattendedMode,
    pub single_query_mode: UnattendedMode,
    pub unattended_mode: UnattendedMode,
}

impl ApprovalPolicy {
    pub fn parse(document: &str) -> io::Result<Self> {
        let document = document_for(document)?;
        let section = document.as_ref().and_then(|root| field(root, "approvals"));
        let mode = match section {
            Some(section) if !section.is_mapping() => match scalar(section) {
                Some(Scalar::Null) => ApprovalMode::Smart,
                _ => ApprovalMode::Manual,
            },
            Some(section) => {
                field(section, "mode").map_or(ApprovalMode::Smart, |value| match scalar(value) {
                    Some(Scalar::Boolean(false)) => ApprovalMode::Off,
                    Some(Scalar::String(value)) => {
                        match value.trim().to_ascii_lowercase().as_str() {
                            "smart" => ApprovalMode::Smart,
                            "off" => ApprovalMode::Off,
                            _ => ApprovalMode::Manual,
                        }
                    }
                    _ => ApprovalMode::Manual,
                })
            }
            None => ApprovalMode::Smart,
        };
        let setting = |name| section.and_then(|section| field(section, name));
        Ok(Self {
            mode,
            timeout: setting("timeout")
                .and_then(timeout)
                .unwrap_or(DEFAULT_TIMEOUT),
            cron_mode: unattended(setting("cron_mode")),
            single_query_mode: unattended(setting("single_query_mode")),
            unattended_mode: unattended(setting("unattended_mode")),
        })
    }
}

/// The `command_allowlist` entries of an upstream `config.yaml`, validated.
///
/// Upstream silently ignores a malformed list; an import fails instead so the
/// operator learns which entry was not carried over. An absent or null key is
/// an empty list, and a scalar string is recovered as YAML the way upstream
/// recovers lists that old `config set` versions serialized as strings.
pub fn parse_command_allowlist(document: &str) -> io::Result<Vec<String>> {
    const NOT_LIST: &str =
        "command_allowlist is a string that is not a YAML list; re-save it as a list of strings";
    let document = document_for(document)?;
    let Some(raw) = document
        .as_ref()
        .and_then(|root| field(root, "command_allowlist"))
    else {
        return Ok(Vec::new());
    };
    let bad = |message: String| io::Error::new(io::ErrorKind::InvalidData, message);
    let (owned, recovered);
    let list = match scalar(raw) {
        Some(Scalar::Null) => return Ok(Vec::new()),
        Some(Scalar::String(text)) => {
            owned = text.to_string();
            recovered = document_for(&owned).map_err(|_| bad(NOT_LIST.into()))?;
            match recovered.as_ref() {
                Some(list) if list.is_sequence() => list,
                _ => return Err(bad(NOT_LIST.into())),
            }
        }
        _ => raw,
    };
    let items = list
        .as_sequence()
        .ok_or_else(|| bad("command_allowlist must be a list of strings".into()))?;
    let mut entries: Vec<String> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let entry = match scalar(item) {
            Some(Scalar::String(text)) => text.to_string(),
            _ => {
                return Err(bad(format!(
                    "command_allowlist entry {} is not a string; quote it or remove it",
                    index + 1
                )));
            }
        };
        if entry.trim().is_empty() || entry.contains('\0') {
            return Err(bad(format!(
                "command_allowlist entry {} is empty or contains a NUL byte; remove it",
                index + 1
            )));
        }
        if !entries.contains(&entry) {
            entries.push(entry);
        }
    }
    Ok(entries)
}

fn unattended(value: Option<&Yaml<'_>>) -> UnattendedMode {
    match value.and_then(scalar) {
        Some(Scalar::String(value))
            if matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "approve" | "off" | "allow" | "yes"
            ) =>
        {
            UnattendedMode::Approve
        }
        _ => UnattendedMode::Deny,
    }
}

fn timeout(value: &Yaml<'_>) -> Option<u64> {
    let seconds = match scalar(value)? {
        Scalar::Integer(value) => value as f64,
        Scalar::FloatingPoint(value) if value.is_finite() => value.into_inner(),
        Scalar::Boolean(value) => u8::from(value).into(),
        Scalar::String(value) => value.trim().parse::<i128>().ok()? as f64,
        _ => return None,
    };
    Some(seconds.clamp(0.0, MAX_TIMEOUT as f64) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_legacy_yaml_booleans_without_enabling_unattended_execution() {
        let policy = ApprovalPolicy::parse(
            "approvals: {mode: off, cron_mode: off, single_query_mode: yes, unattended_mode: 'off'}",
        )
        .unwrap();
        assert_eq!(policy.mode, ApprovalMode::Off);
        assert_eq!(policy.cron_mode, UnattendedMode::Deny);
        assert_eq!(policy.single_query_mode, UnattendedMode::Deny);
        assert_eq!(policy.unattended_mode, UnattendedMode::Approve);
    }

    #[test]
    fn reads_command_allowlist_and_rejects_malformed_entries() {
        let parse = |text: &str| parse_command_allowlist(text);
        assert!(parse("model: x").unwrap().is_empty());
        assert!(parse("command_allowlist:").unwrap().is_empty());
        assert_eq!(
            parse("command_allowlist: [git status, ls *, git status]").unwrap(),
            ["git status", "ls *"]
        );
        assert_eq!(
            parse("command_allowlist: '[\"a b\", c]'").unwrap(),
            ["a b", "c"]
        );
        for bad in [
            "command_allowlist: 3",
            "command_allowlist: {a: b}",
            "command_allowlist: [ok, 7]",
            "command_allowlist: [ok, null]",
            "command_allowlist: ['  ']",
            "command_allowlist: not a list",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let error = parse("command_allowlist: [ok, 7]").unwrap_err().to_string();
        assert!(error.contains("entry 2"), "{error}");
    }

    #[test]
    fn bounds_timeouts_for_platform_waits() {
        for (value, seconds) in [
            ("-5", 0),
            ("'120'", 120),
            ("1.0e+18", MAX_TIMEOUT),
            ("soon", DEFAULT_TIMEOUT),
        ] {
            let config = format!("approvals: {{timeout: {value}}}");
            assert_eq!(ApprovalPolicy::parse(&config).unwrap().timeout, seconds);
        }
    }
}

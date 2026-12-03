use std::io;

use saphyr::{Scalar, ScalarStyle, Yaml, YamlLoader};
use saphyr_parser::Parser;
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
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid profile YAML");
        let mut loader = YamlLoader::<Yaml<'_>>::default();
        // Python's YAML 1.1 loader distinguishes plain yes/off from quoted strings.
        loader.early_parse(false);
        Parser::new_from_str(document)
            .load(&mut loader, true)
            .map_err(|_| invalid())?;
        if loader.error().is_some() {
            return Err(invalid());
        }
        let documents = loader.into_documents();
        let section = match documents.as_slice() {
            [] => None,
            [root] => field(root, "approvals"),
            _ => return Err(invalid()),
        };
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

fn field<'doc, 'input>(node: &'doc Yaml<'input>, name: &str) -> Option<&'doc Yaml<'input>> {
    node.as_mapping()?.iter().find_map(|(key, value)| {
        matches!(scalar(key), Some(Scalar::String(key)) if key == name).then_some(value)
    })
}

fn scalar<'a>(node: &'a Yaml<'_>) -> Option<Scalar<'a>> {
    let Yaml::Representation(text, style, tag) = node else {
        return None;
    };
    if *style == ScalarStyle::Plain && tag.is_none() {
        match text.as_ref() {
            "yes" | "Yes" | "YES" | "on" | "On" | "ON" => return Some(Scalar::Boolean(true)),
            "no" | "No" | "NO" | "off" | "Off" | "OFF" => return Some(Scalar::Boolean(false)),
            _ => {}
        }
    }
    Scalar::parse_from_cow_and_metadata(text.as_ref().into(), *style, tag.as_ref())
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

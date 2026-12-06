use std::io;

use saphyr::Scalar;

use crate::yaml::{document_for, field, scalar};

/// The backend selections of the `web` section: `backend` serves both tools unless
/// `search_backend` or `extract_backend` pins one capability. Values are trimmed and
/// lower-cased; an empty string means unset, as upstream's `_configured_backend` reads them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebConfig {
    pub backend: String,
    pub search_backend: String,
    pub extract_backend: String,
}

impl WebConfig {
    /// A missing or non-mapping `web` section leaves every selection unset.
    pub fn parse(document: &str) -> io::Result<Self> {
        let root = document_for(document)?;
        let Some(section) = root.as_ref().and_then(|root| field(root, "web")) else {
            return Ok(Self::default());
        };
        if !section.is_mapping() {
            return Ok(Self::default());
        }
        let read = |name: &str| {
            field(section, name)
                .and_then(|node| match scalar(node) {
                    Some(Scalar::String(text)) => Some(text.trim().to_lowercase()),
                    _ => None,
                })
                .unwrap_or_default()
        };
        Ok(Self {
            backend: read("backend"),
            search_backend: read("search_backend"),
            extract_backend: read("extract_backend"),
        })
    }
}

/// The `security.website_blocklist` section as upstream's `tools/website_policy.py` reads it.
/// `enabled` defaults to off; list fields keep only their string items.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebsiteBlocklist {
    pub enabled: bool,
    pub domains: Vec<String>,
    pub shared_files: Vec<String>,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

/// An empty or null section counts as an empty mapping; other non-mappings are errors.
fn mapping_section<'doc, 'input>(
    parent: &'doc saphyr::Yaml<'input>,
    name: &str,
    label: &str,
) -> io::Result<Option<&'doc saphyr::Yaml<'input>>> {
    match field(parent, name) {
        None => Ok(None),
        Some(node) if node.is_mapping() => Ok(Some(node)),
        Some(node) if matches!(scalar(node), Some(Scalar::Null)) => Ok(None),
        Some(_) => Err(invalid(format!("{label} must be a mapping"))),
    }
}

fn list_field(section: &saphyr::Yaml<'_>, name: &str) -> io::Result<Vec<String>> {
    let Some(node) = field(section, name) else {
        return Ok(Vec::new());
    };
    if let Some(items) = node.as_sequence() {
        return Ok(items
            .iter()
            .filter_map(|item| match scalar(item) {
                Some(Scalar::String(text)) => Some(text.to_string()),
                _ => None,
            })
            .collect());
    }
    // Python coerces falsy values to an empty list before the type check.
    let falsy = match scalar(node) {
        Some(Scalar::Null | Scalar::Boolean(false) | Scalar::Integer(0)) => true,
        Some(Scalar::String(text)) => text.is_empty(),
        Some(Scalar::FloatingPoint(value)) => f64::from(value) == 0.0,
        _ => node.as_mapping().is_some_and(|map| map.is_empty()),
    };
    if falsy {
        Ok(Vec::new())
    } else {
        Err(invalid(format!(
            "security.website_blocklist.{name} must be a list"
        )))
    }
}

impl WebsiteBlocklist {
    /// Errors carry upstream's `WebsitePolicyError` wording; callers fail open on them.
    pub fn parse(document: &str) -> io::Result<Self> {
        let root = document_for(document).map_err(|_| invalid("Invalid config YAML"))?;
        let Some(root) = root else {
            return Ok(Self::default());
        };
        if !root.is_mapping() {
            return Err(invalid("config root must be a mapping"));
        }
        let Some(security) = mapping_section(&root, "security", "security")? else {
            return Ok(Self::default());
        };
        let Some(section) =
            mapping_section(security, "website_blocklist", "security.website_blocklist")?
        else {
            return Ok(Self::default());
        };
        let enabled = match field(section, "enabled") {
            None => false,
            Some(node) => match scalar(node) {
                Some(Scalar::Boolean(value)) => value,
                _ => {
                    return Err(invalid(
                        "security.website_blocklist.enabled must be a boolean",
                    ));
                }
            },
        };
        Ok(Self {
            enabled,
            domains: list_field(section, "domains")?,
            shared_files: list_field(section, "shared_files")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_website_blocklist() {
        let list = WebsiteBlocklist::parse(
            "security:\n  website_blocklist:\n    enabled: true\n    domains: [a.com, 5, '*.b.org']\n    shared_files:\n",
        )
        .unwrap();
        assert!(list.enabled);
        assert_eq!(list.domains, ["a.com", "*.b.org"]);
        assert!(list.shared_files.is_empty());
        assert_eq!(
            WebsiteBlocklist::parse("").unwrap(),
            WebsiteBlocklist::default()
        );
        assert!(!WebsiteBlocklist::parse("security:\n").unwrap().enabled);
    }

    #[test]
    fn website_blocklist_type_errors_match_upstream_wording() {
        let message = |doc: &str| WebsiteBlocklist::parse(doc).unwrap_err().to_string();
        assert_eq!(message("- a\n"), "config root must be a mapping");
        assert_eq!(message("security: x\n"), "security must be a mapping");
        assert_eq!(
            message("security:\n  website_blocklist: x\n"),
            "security.website_blocklist must be a mapping"
        );
        assert_eq!(
            message("security:\n  website_blocklist:\n    enabled: 'yes'\n"),
            "security.website_blocklist.enabled must be a boolean"
        );
        assert_eq!(
            message("security:\n  website_blocklist:\n    domains: a.com\n"),
            "security.website_blocklist.domains must be a list"
        );
    }

    #[test]
    fn reads_the_three_selections() {
        let config = WebConfig::parse(
            "web:\n  backend: ' Tavily '\n  search_backend: brave-free\n  extract_backend: null\n",
        )
        .unwrap();
        assert_eq!(config.backend, "tavily");
        assert_eq!(config.search_backend, "brave-free");
        assert_eq!(config.extract_backend, "");
    }

    #[test]
    fn missing_or_malformed_sections_are_unset() {
        assert_eq!(WebConfig::parse("").unwrap(), WebConfig::default());
        assert_eq!(
            WebConfig::parse("web: nope\n").unwrap(),
            WebConfig::default()
        );
    }
}

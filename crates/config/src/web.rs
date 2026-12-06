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

#[cfg(test)]
mod tests {
    use super::*;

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

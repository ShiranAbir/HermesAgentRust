use std::io;

use saphyr::Scalar;

use crate::yaml::{document_for, field, scalar};

/// The `terminal` section's execution backend, upstream's `TERMINAL_ENV` (default `local`).
/// The name is returned as written, trimmed; whether it is a known backend is for the
/// execution crate to decide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalConfig {
    pub backend: String,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            backend: "local".into(),
        }
    }
}

impl TerminalConfig {
    /// A missing or non-mapping `terminal` section, or an unset or empty `backend`, selects
    /// `local`.
    pub fn parse(document: &str) -> io::Result<Self> {
        let root = document_for(document)?;
        let backend = root
            .as_ref()
            .and_then(|root| field(root, "terminal"))
            .filter(|section| section.is_mapping())
            .and_then(|section| field(section, "backend"))
            .and_then(|node| match scalar(node) {
                Some(Scalar::String(text)) => Some(text.trim().to_owned()),
                Some(Scalar::Boolean(flag)) => Some(if flag { "True" } else { "False" }.to_owned()),
                Some(Scalar::Integer(number)) => Some(number.to_string()),
                _ => None,
            })
            .filter(|name| !name.is_empty());
        Ok(Self {
            backend: backend.unwrap_or_else(|| "local".into()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_local() {
        assert_eq!(TerminalConfig::parse("").unwrap().backend, "local");
        assert_eq!(
            TerminalConfig::parse("terminal:\n  cwd: .\n")
                .unwrap()
                .backend,
            "local"
        );
        assert_eq!(
            TerminalConfig::parse("terminal:\n  backend: ''\n")
                .unwrap()
                .backend,
            "local"
        );
    }

    #[test]
    fn reads_the_backend() {
        assert_eq!(
            TerminalConfig::parse("terminal:\n  backend: docker\n")
                .unwrap()
                .backend,
            "docker"
        );
    }
}

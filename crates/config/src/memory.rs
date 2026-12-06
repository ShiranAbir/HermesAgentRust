use std::io;

use saphyr::Scalar;

use crate::yaml::{document_for, field, scalar};

const DEFAULT_MEMORY_LIMIT: usize = 2200;
const DEFAULT_USER_LIMIT: usize = 1375;

/// The `memory` section settings that govern the built-in MEMORY.md and USER.md stores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryConfig {
    pub memory_enabled: bool,
    pub user_profile_enabled: bool,
    pub memory_char_limit: usize,
    pub user_char_limit: usize,
    /// `memory.write_approval`: stage writes for `/memory approve` (default off).
    pub write_approval: bool,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            memory_enabled: true,
            user_profile_enabled: true,
            memory_char_limit: DEFAULT_MEMORY_LIMIT,
            user_char_limit: DEFAULT_USER_LIMIT,
            write_approval: false,
        }
    }
}

impl MemoryConfig {
    /// Parse like upstream's `get_builtin_memory_config`: a missing or malformed section
    /// leaves every default, flags use the shared truthy string set, and a limit that is
    /// not an integer keeps its default.
    pub fn parse(document: &str) -> io::Result<Self> {
        let mut config = Self::default();
        let root = document_for(document)?;
        let Some(section) = root.as_ref().and_then(|root| field(root, "memory")) else {
            return Ok(config);
        };
        if !section.is_mapping() {
            return Ok(config);
        }
        let flag = |name: &str| {
            field(section, name).is_none_or(|node| match scalar(node) {
                Some(Scalar::Null) | None => true,
                Some(Scalar::Boolean(value)) => value,
                Some(Scalar::Integer(value)) => value != 0,
                Some(Scalar::FloatingPoint(value)) => value.into_inner() != 0.0,
                Some(Scalar::String(text)) => matches!(
                    text.trim().to_lowercase().as_str(),
                    "1" | "true" | "yes" | "on"
                ),
            })
        };
        let limit = |name: &str, default: usize| {
            field(section, name)
                .and_then(|node| match scalar(node) {
                    Some(Scalar::Integer(value)) => usize::try_from(value).ok(),
                    _ => None,
                })
                .unwrap_or(default)
        };
        config.memory_enabled = flag("memory_enabled");
        config.user_profile_enabled = flag("user_profile_enabled");
        config.memory_char_limit = limit("memory_char_limit", DEFAULT_MEMORY_LIMIT);
        config.user_char_limit = limit("user_char_limit", DEFAULT_USER_LIMIT);
        // `_normalize_enabled`: a bool, or a string from the truthy set; anything else is off.
        config.write_approval =
            field(section, "write_approval").is_some_and(|node| match scalar(node) {
                Some(Scalar::Boolean(value)) => value,
                Some(Scalar::String(text)) => matches!(
                    text.trim().to_lowercase().as_str(),
                    "on" | "true" | "yes" | "1" | "approve" | "enabled"
                ),
                _ => false,
            });
        Ok(config)
    }

    pub fn any_enabled(&self) -> bool {
        self.memory_enabled || self.user_profile_enabled
    }
}

#[cfg(test)]
mod tests {
    use super::MemoryConfig;

    #[test]
    fn defaults_apply_without_a_section_or_with_a_malformed_one() {
        assert_eq!(MemoryConfig::parse("").unwrap(), MemoryConfig::default());
        assert_eq!(
            MemoryConfig::parse("memory: nope\n").unwrap(),
            MemoryConfig::default()
        );
    }

    #[test]
    fn flags_and_limits_are_read() {
        let config = MemoryConfig::parse(
            "memory:\n  memory_enabled: false\n  user_profile_enabled: 'on'\n  memory_char_limit: 100\n  user_char_limit: abc\n",
        )
        .unwrap();
        assert!(!config.memory_enabled);
        assert!(config.user_profile_enabled);
        assert_eq!(config.memory_char_limit, 100);
        assert_eq!(config.user_char_limit, 1375);
        let off = MemoryConfig::parse("memory:\n  memory_enabled: 'off'\n").unwrap();
        assert!(!off.memory_enabled);
    }
}

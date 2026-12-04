use std::io;

use saphyr::{Scalar, Yaml};

use crate::yaml::{document_for, field, scalar};

#[derive(Default)]
pub struct ModelConfig {
    pub model: Option<String>,
    pub base_url: Option<String>,
    pub api_mode: Option<String>,
}

impl ModelConfig {
    pub fn parse(source: &str) -> io::Result<Self> {
        let Some(root) = document_for(source)? else {
            return Ok(Self::default());
        };
        let model = field(&root, "model");
        let model_setting = |key| model.and_then(|model| field(model, key)).and_then(text);
        let model_name = model.and_then(|model| {
            text(model).or_else(|| {
                ["default", "model", "name"].iter().find_map(|key| {
                    let candidate = field(model, key)?;
                    text(candidate)
                        .or_else(|| field(candidate, "model").and_then(text))
                        .or_else(|| field(candidate, "default").and_then(text))
                })
            })
        });
        let base_url = model_setting("base_url")
            .or_else(|| field(&root, "base_url").and_then(text))
            .or_else(|| field(&root, "api_base").and_then(text))
            .or_else(|| model_setting("api_base"));
        Ok(Self {
            model: model_name,
            base_url,
            api_mode: model_setting("api_mode"),
        })
    }
}

fn text(node: &Yaml<'_>) -> Option<String> {
    match scalar(node)? {
        Scalar::String(value) if !value.trim().is_empty() => Some(value.trim().to_owned()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::ModelConfig;

    #[test]
    fn keeps_canonical_model_and_endpoint_fields_ahead_of_legacy_aliases() {
        let options = ModelConfig::parse(
            "api_base: https://root.example\nmodel: {default: {model: current}, name: legacy, base_url: https://current.example, api_base: https://legacy.example, api_mode: anthropic}",
        ).unwrap();
        assert_eq!(options.model.as_deref(), Some("current"));
        assert_eq!(options.base_url.as_deref(), Some("https://current.example"));
        assert_eq!(options.api_mode.as_deref(), Some("anthropic"));
        let legacy = ModelConfig::parse("model: legacy\nbase_url: https://root.example").unwrap();
        assert_eq!(legacy.model.as_deref(), Some("legacy"));
        assert_eq!(legacy.base_url.as_deref(), Some("https://root.example"));
    }
}

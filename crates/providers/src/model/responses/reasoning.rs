//! Request-side reasoning controls for the generic Responses route, mirroring
//! `agent/transports/codex.py` `_resolve_reasoning` / `_reasoning_fields` and
//! `agent/reasoning_effort.py` at the pinned upstream commit.

use hermes_config::model::ReasoningConfig;
use reqwest::Url;
use serde_json::{Value, json};

const LADDER: [&str; 8] = [
    "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
];
const GPT56: [&str; 6] = ["none", "low", "medium", "high", "xhigh", "max"];
const LEGACY: [&str; 5] = ["none", "low", "medium", "high", "xhigh"];
const ASTRA: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

fn bare(model: &str) -> String {
    let lower = model.trim().to_lowercase();
    lower.rsplit('/').next().unwrap_or("").to_owned()
}

fn is_astra(model: &str) -> bool {
    matches!(bare(model).as_str(), "gpt-6-astra" | "gpt-6-astra-900k")
}

fn is_gpt62(bare: &str) -> bool {
    matches!(bare, "gpt-6.2-astra" | "gpt-6.2-sol")
}

fn host(base_url: &str) -> String {
    Url::parse(base_url)
        .ok()
        .and_then(|url| {
            url.host_str()
                .map(|h| h.trim_end_matches('.').to_lowercase())
        })
        .unwrap_or_default()
}

fn openai_origin(base_url: &str) -> bool {
    host(base_url) == "api.openai.com"
}

/// `openai_model_rejects_reasoning`: chat-era OpenAI ids that 400 on any
/// `reasoning` key.
fn rejects_reasoning(model: &str) -> bool {
    let name = bare(model);
    let name = name.strip_prefix("ft:").unwrap_or(&name);
    name.starts_with("gpt-3.5")
        || name.starts_with("chatgpt-")
        || name
            .strip_prefix("gpt-4")
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()))
}

/// `codex_supported_efforts`.
fn codex_supported(model: &str) -> &'static [&'static str] {
    let bare = bare(model);
    if is_astra(model) || is_gpt62(&bare) || bare.starts_with("gpt-6.1-sol") {
        &ASTRA
    } else if bare.contains("gpt-5.6")
        || bare.starts_with("gpt-6-sol")
        || bare.starts_with("gpt-6-luna")
        || matches!(
            bare.as_str(),
            "gpt-daybreak-blue-latest" | "gpt-daybreak-blue-latest-900k"
        )
    {
        &GPT56
    } else {
        &LEGACY
    }
}

/// `_codex_efforts_for_route` for a non-Codex-backend endpoint.
fn route_efforts(model: &str, base_url: &str) -> &'static [&'static str] {
    if openai_origin(base_url) && rejects_reasoning(model) {
        return &[];
    }
    let official = if is_gpt62(&bare(model)) {
        matches!(
            host(base_url).as_str(),
            "api.openai.com" | "us.api.openai.com" | "eu.api.openai.com"
        )
    } else {
        is_astra(model) && openai_origin(base_url)
    };
    if is_astra(model) && !official {
        return &LEGACY;
    }
    codex_supported(model)
}

/// `clamp_effort`: nearest weaker supported level, never escalating.
fn clamp(effort: &str, supported: &[&str]) -> String {
    let requested = effort.trim().to_lowercase();
    let supported: Vec<&str> = supported
        .iter()
        .copied()
        .filter(|level| LADDER.contains(level))
        .collect();
    if requested.is_empty() || supported.is_empty() || supported.contains(&requested.as_str()) {
        return effort.to_owned();
    }
    let Some(rank) = LADDER.iter().position(|level| *level == requested) else {
        return effort.to_owned();
    };
    let candidates: Vec<usize> = supported
        .iter()
        .filter(|level| **level != "none")
        .filter_map(|level| LADDER.iter().position(|l| l == level))
        .collect();
    let chosen = candidates
        .iter()
        .copied()
        .filter(|index| *index < rank)
        .max()
        .or_else(|| candidates.iter().copied().min());
    chosen.map_or_else(|| effort.to_owned(), |index| LADDER[index].to_owned())
}

/// `(effort, enabled)` from `_resolve_reasoning` for the generic route.
fn resolve(
    model: &str,
    base_url: &str,
    config: Option<&ReasoningConfig>,
) -> (Option<String>, bool) {
    let mut effort = "medium".to_owned();
    let mut enabled = true;
    match config {
        Some(ReasoningConfig::Disabled) => enabled = false,
        Some(ReasoningConfig::Effort(level)) => effort.clone_from(level),
        None => {}
    }
    let supported = route_efforts(model, base_url);
    if supported.is_empty() {
        return (None, false);
    }
    if !enabled {
        let has_none = supported.contains(&"none");
        return (has_none.then(|| "none".to_owned()), false);
    }
    (Some(clamp(&effort, supported)), true)
}

/// The `reasoning` / `include` request fields (`_reasoning_fields`, generic
/// branch). Returns `(reasoning, include)`.
pub(super) fn fields(
    model: &str,
    base_url: &str,
    config: Option<&ReasoningConfig>,
) -> (Option<Value>, Vec<&'static str>) {
    const INCLUDE: &str = "reasoning.encrypted_content";
    let (effort, enabled) = resolve(model, base_url, config);
    if enabled {
        let effort = effort.unwrap_or_default();
        (
            Some(json!({"effort": effort, "summary": "auto"})),
            vec![INCLUDE],
        )
    } else if effort.as_deref() == Some("none") {
        (Some(json!({"effort": "none"})), Vec::new())
    } else {
        (None, Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effort(model: &str, url: &str, config: Option<ReasoningConfig>) -> Option<String> {
        fields(model, url, config.as_ref())
            .0
            .and_then(|v| v["effort"].as_str().map(str::to_owned))
    }

    #[test]
    fn clamps_to_nearest_weaker_level_and_handles_disable() {
        let loopback = "http://127.0.0.1:1/v1";
        let level = |l: &str| Some(ReasoningConfig::Effort(l.into()));
        assert_eq!(effort("m", loopback, None).as_deref(), Some("medium"));
        assert_eq!(
            effort("m", loopback, level("ultra")).as_deref(),
            Some("xhigh")
        );
        assert_eq!(
            effort("m", loopback, level("minimal")).as_deref(),
            Some("low")
        );
        assert_eq!(
            effort("gpt-5.6", loopback, level("max")).as_deref(),
            Some("max")
        );
        assert_eq!(
            effort("m", loopback, level("Fast")).as_deref(),
            Some("Fast")
        );
        assert_eq!(
            effort("m", loopback, Some(ReasoningConfig::Disabled)).as_deref(),
            Some("none")
        );
        // Astra has no wire disable level and is legacy off the official host.
        assert_eq!(
            fields(
                "gpt-6-astra",
                "https://api.openai.com/v1",
                Some(&ReasoningConfig::Disabled)
            )
            .0,
            None
        );
        assert_eq!(effort("gpt-4o", "https://api.openai.com/v1", None), None);
        assert!(
            fields("gpt-4o", "https://api.openai.com/v1", None)
                .1
                .is_empty()
        );
        assert_eq!(effort("gpt-4o", loopback, None).as_deref(), Some("medium"));
    }
}

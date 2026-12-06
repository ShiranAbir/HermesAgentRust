//! `api_mode` resolution: which wire protocol a route speaks.

use anyhow::Result;
use reqwest::Url;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApiMode {
    ChatCompletions,
    AnthropicMessages,
    CodexResponses,
}

impl ApiMode {
    /// The `api_mode` spelling stored in config and session rows.
    pub fn wire_name(self) -> &'static str {
        match self {
            Self::ChatCompletions => "chat_completions",
            Self::AnthropicMessages => "anthropic_messages",
            Self::CodexResponses => "codex_responses",
        }
    }

    pub fn resolve(
        cli_mode: Option<Self>,
        configured_mode: Option<&str>,
        base_url: &str,
    ) -> Result<Self> {
        if let Some(mode) = cli_mode {
            return Ok(mode);
        }
        if let Some(mode) = configured_mode {
            return Self::configured(Some(mode));
        }
        Ok(Self::infer_from_url(base_url))
    }

    pub fn configured(value: Option<&str>) -> Result<Self> {
        match value.map(str::to_ascii_lowercase).as_deref() {
            None
            | Some(
                "chat_completions" | "openai" | "openai_chat" | "openai-chat" | "chat-completions"
                | "chatcompletions",
            ) => Ok(Self::ChatCompletions),
            Some("anthropic_messages" | "anthropic" | "anthropic-messages" | "messages") => {
                Ok(Self::AnthropicMessages)
            }
            Some("codex_responses" | "responses") => Ok(Self::CodexResponses),
            _ => anyhow::bail!("unsupported profile model.api_mode"),
        }
    }

    pub fn infer_from_url(base_url: &str) -> Self {
        let Ok(url) = Url::parse(base_url.trim()) else {
            return Self::ChatCompletions;
        };
        let hostname = url
            .host_str()
            .unwrap_or_default()
            .trim_end_matches('.')
            .to_ascii_lowercase();
        match hostname.as_str() {
            "api.anthropic.com" => return Self::AnthropicMessages,
            "api.x.ai" | "api.meta.ai" | "api.router.com" => return Self::CodexResponses,
            // This host is explicitly pinned to Chat Completions by the upstream helper.
            "api.actual.inc" => return Self::ChatCompletions,
            _ => {}
        }
        if hostname == "api.openai.com" || hostname.ends_with(".api.openai.com") {
            return Self::CodexResponses;
        }
        let path = url.path().to_ascii_lowercase();
        let path = path.trim_end_matches('/');
        if path.ends_with("/anthropic")
            || path.ends_with("/anthropic/v1")
            || (hostname == "api.kimi.com" && path.contains("/coding"))
        {
            return Self::AnthropicMessages;
        }
        Self::ChatCompletions
    }
}

#[cfg(test)]
mod api_mode_tests {
    use super::ApiMode;

    #[test]
    fn infers_pinned_native_modes_without_matching_lookalikes_or_path_spoofs() {
        for url in [
            "https://api.anthropic.com/v1",
            "https://gateway.example/anthropic",
            "https://gateway.example/anthropic/v1/",
            "https://api.kimi.com/coding",
        ] {
            assert_eq!(
                ApiMode::infer_from_url(url),
                ApiMode::AnthropicMessages,
                "{url}"
            );
        }
        for url in [
            "https://api.openai.com/v1",
            "https://us.api.openai.com/v1",
            "https://api.x.ai/v1",
            "https://api.meta.ai/v1",
            "https://api.router.com/v1",
        ] {
            assert_eq!(
                ApiMode::infer_from_url(url),
                ApiMode::CodexResponses,
                "{url}"
            );
        }
        for url in [
            "https://api.actual.inc/v1",
            "https://custom.example/v1",
            "https://api.anthropic.com.attacker.test/v1",
            "https://api.openai.com.attacker.test/v1",
            "https://proxy.example/api.anthropic.com/v1",
            "https://proxy.example/api.openai.com/v1",
            "https://api.kimi.com.attacker.test/coding",
        ] {
            assert_eq!(
                ApiMode::infer_from_url(url),
                ApiMode::ChatCompletions,
                "{url}"
            );
        }
    }

    #[test]
    fn explicit_cli_and_profile_modes_precede_url_inference() {
        assert_eq!(
            ApiMode::resolve(
                Some(ApiMode::ChatCompletions),
                Some("anthropic"),
                "https://api.openai.com/v1",
            )
            .unwrap(),
            ApiMode::ChatCompletions,
        );
        assert_eq!(
            ApiMode::resolve(None, Some("anthropic"), "https://api.openai.com/v1",).unwrap(),
            ApiMode::AnthropicMessages,
        );
    }
}

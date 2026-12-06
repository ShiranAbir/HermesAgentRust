//! `auxiliary.<task>` routing (`agent/auxiliary_client.py::_resolve_task_provider_model`): a
//! task with its own provider, `base_url` or `api_key` talks to that endpoint instead of the main
//! one. Only the `compression` task has a caller in the port.
//!
//! TODO: resolve keys through the profile credential store once `credentials.rs` lands; until
//! then they come from the route's `api_key`, its `key_env` variable, the provider's standard
//! variable, or the adapter's ambient `HERMES_*_API_KEY`.

use std::env;

use hermes_config::model::{AuxiliaryRoute, CompressionConfig};

use crate::ApiMode;
use crate::model::{ChatModel, Completions, Messages, Responses};

/// Direct-API providers with a known endpoint: (name, base URL, key variable).
const NAMED_PROVIDERS: [(&str, &str, &str); 3] = [
    ("openai", "https://api.openai.com/v1", "OPENAI_API_KEY"),
    (
        "anthropic",
        "https://api.anthropic.com",
        "ANTHROPIC_API_KEY",
    ),
    (
        "openrouter",
        "https://openrouter.ai/api/v1",
        "OPENROUTER_API_KEY",
    ),
];

/// Apply the profile's `auxiliary.compression` to `model`: the main-route summary model, or the
/// task's own endpoint.
pub fn apply(model: ChatModel, main_model: &str, config: &CompressionConfig) -> ChatModel {
    let route = config
        .auxiliary
        .as_ref()
        .and_then(|route| resolve(route, main_model));
    model
        .with_summary_model(config.summary_model.clone())
        .with_auxiliary(route)
}

/// The model for `route` and the provider label its usage is billed under. A route that does not
/// resolve (an unknown provider name, an unusable URL) is ignored, so summaries stay on the main
/// model as upstream's unresolved-provider fallback does.
fn resolve(route: &AuxiliaryRoute, main_model: &str) -> Option<(ChatModel, String)> {
    let provider = route.provider.as_deref();
    let named = provider.and_then(|name| NAMED_PROVIDERS.iter().find(|entry| entry.0 == name));
    let base_url = match (&route.base_url, named) {
        (Some(url), _) => url.clone(),
        (None, Some((name, default, _))) => match *name {
            "openai" => env::var("OPENAI_BASE_URL")
                .ok()
                .map(|url| url.trim().trim_end_matches('/').to_owned())
                .filter(|url| !url.is_empty())
                .unwrap_or_else(|| (*default).to_owned()),
            _ => (*default).to_owned(),
        },
        (None, None) => return None,
    };
    let model = route.model.clone().unwrap_or_else(|| main_model.to_owned());
    let mode = ApiMode::resolve(None, route.api_mode.as_deref(), &base_url).ok()?;
    let key = route
        .api_key
        .clone()
        .or_else(|| route.key_env.as_deref().and_then(env_key))
        .or_else(|| named.and_then(|(_, _, variable)| env_key(variable)));
    let chat = match mode {
        ApiMode::ChatCompletions => {
            let model =
                Completions::with_system_prompt(&base_url, model, false, Vec::new(), None).ok()?;
            ChatModel::Completions(match key {
                Some(key) => model.with_api_key(key),
                None => model,
            })
        }
        ApiMode::AnthropicMessages => {
            let model =
                Messages::with_system_prompt(&base_url, model, false, Vec::new(), None).ok()?;
            ChatModel::Messages(match key {
                Some(key) => model.with_api_key(&key).ok()?,
                None => model,
            })
        }
        ApiMode::CodexResponses => {
            let model =
                Responses::with_system_prompt(&base_url, model, false, Vec::new(), None).ok()?;
            ChatModel::Responses(match key {
                Some(key) => model.with_api_key(key),
                None => model,
            })
        }
    };
    let label = provider.map_or_else(|| "custom".to_owned(), str::to_owned);
    Some((chat, label))
}

fn env_key(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

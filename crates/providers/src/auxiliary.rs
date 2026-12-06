//! `auxiliary.<task>` routing (`agent/auxiliary_client.py::_resolve_task_provider_model`): a
//! task with its own provider, `base_url` or `api_key` talks to that endpoint instead of the main
//! one. The `compression` and `background_review` tasks have callers in the port.
//!
//! Keys and `OPENAI_BASE_URL` resolve through the selected profile's `.env` (`credentials`), then the
//! process environment. The key order is the route's `api_key`, its `key_env` variable, the
//! provider's standard variable, then the adapter's ambient `HERMES_*_API_KEY`.

use hermes_config::model::{AuxiliaryRoute, CompressionConfig};
use hermes_config::providers::{CustomProvider, CustomProviders};

use crate::api_mode::ApiMode;
use crate::model::ChatModel;
use hermes_config::credentials;

/// Apply the profile's `auxiliary.compression` to `model`: the main-route summary model, or the
/// task's own endpoint.
pub fn apply(
    model: ChatModel,
    main_model: &str,
    config: &CompressionConfig,
    providers: &CustomProviders,
) -> ChatModel {
    let route = config
        .auxiliary
        .as_ref()
        .and_then(|route| resolve(route, main_model, providers, Vec::new(), None));
    model
        .with_summary_model(config.summary_model.clone())
        .with_auxiliary(route)
}

/// The model for `route` and the provider label its usage is billed under. A route that does not
/// resolve (an unknown provider name, an unusable URL) is ignored, so summaries stay on the main
/// model as upstream's unresolved-provider fallback does.
///
/// `definitions` and `system_prompt` become the client's tool schemas and system prompt; the
/// compression summary route sends none.
pub fn resolve(
    route: &AuxiliaryRoute,
    main_model: &str,
    providers: &CustomProviders,
    definitions: Vec<serde_json::Value>,
    system_prompt: Option<String>,
) -> Option<(ChatModel, String)> {
    let provider = route.provider.as_deref();
    if let Some(entry) = provider.and_then(|name| crate::custom::find(providers, name)) {
        return resolve_custom(route, main_model, entry, definitions, system_prompt);
    }
    let named = provider.and_then(crate::registry::profile);
    let base_url = match (&route.base_url, named) {
        (Some(url), _) => url.clone(),
        (None, Some(profile)) => profile
            .aux_base_url_env
            .and_then(credentials::secret)
            .map(|url| url.trim_end_matches('/').to_owned())
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| profile.base_url.to_owned()),
        (None, None) => return None,
    };
    let model = route.model.clone().unwrap_or_else(|| main_model.to_owned());
    let mode = ApiMode::resolve(None, route.api_mode.as_deref(), &base_url).ok()?;
    let key = route
        .api_key
        .clone()
        .or_else(|| route.key_env.as_deref().and_then(credentials::secret))
        .or_else(|| named.and_then(|profile| credentials::secret(profile.key_env)));
    let transport = crate::registry::transport(mode);
    let mut chat = transport
        .plain(&base_url, model, definitions, system_prompt)
        .ok()?;
    if let Some(key) = key {
        chat = transport.with_key(chat, key).ok()?;
    }
    let label = provider.map_or_else(|| "custom".to_owned(), str::to_owned);
    Some((chat, label))
}

/// A route naming a `providers:` / `custom_providers:` entry: the route's own `base_url`, key and
/// `api_mode` compose over the entry's, which supplies whatever the route leaves blank
/// (`_resolve_named_custom_branch`). The route's `key_env` outranks the entry's own credential.
fn resolve_custom(
    route: &AuxiliaryRoute,
    main_model: &str,
    entry: &CustomProvider,
    definitions: Vec<serde_json::Value>,
    system_prompt: Option<String>,
) -> Option<(ChatModel, String)> {
    let key = route
        .api_key
        .clone()
        .or_else(|| route.key_env.as_deref().and_then(credentials::secret));
    let resolved = crate::custom::route(
        entry,
        route.base_url.as_deref(),
        key,
        None,
        route.api_mode.as_deref(),
    );
    let model = route
        .model
        .clone()
        .or_else(|| resolved.model.clone())
        .unwrap_or_else(|| main_model.to_owned());
    let base_url = &resolved.base_url;
    let chat = crate::registry::transport(resolved.mode)
        .plain(base_url, model, definitions, system_prompt)
        .ok()?;
    let chat = crate::custom::finish(chat, &resolved).ok()?;
    Some((chat, resolved.provider))
}

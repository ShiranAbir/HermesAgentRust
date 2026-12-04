use std::env;
use std::future::Future;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Value, json};
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;

const DEFAULT_HOST: &str = "127.0.0.1";
const DEFAULT_PORT: u16 = 8642;
const VERSION: &str = match option_env!("HERMES_VERSION") {
    Some(version) => version,
    None => "unknown",
};

#[derive(Clone)]
struct GatewayState {
    api_key: Arc<str>,
    model_name: Arc<str>,
}

impl GatewayState {
    fn from_environment(profile_name: Option<&str>) -> Result<Self> {
        let api_key = env::var("API_SERVER_KEY").unwrap_or_default();
        ensure!(
            has_usable_api_key(&api_key),
            "API_SERVER_KEY is required and must be a non-placeholder secret of at least 16 characters"
        );
        let model_name = resolve_model_name(
            profile_name,
            env::var("API_SERVER_MODEL_NAME").ok().as_deref(),
        );
        Ok(Self {
            api_key: Arc::from(api_key.trim()),
            model_name: Arc::from(model_name),
        })
    }
}

fn resolve_model_name(profile_name: Option<&str>, explicit: Option<&str>) -> String {
    explicit
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            profile_name
                .filter(|name| !matches!(*name, "default" | "custom"))
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "hermes-agent".to_owned())
}

pub async fn run(profile_name: Option<&str>) -> Result<()> {
    let state = GatewayState::from_environment(profile_name)?;
    let host = env::var("API_SERVER_HOST")
        .ok()
        .filter(|host| !host.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_HOST.to_owned());
    let port = env::var("API_SERVER_PORT")
        .ok()
        .and_then(|port| port.parse::<u16>().ok())
        .unwrap_or(DEFAULT_PORT);
    let listener = TcpListener::bind((host.as_str(), port))
        .await
        .with_context(|| format!("bind API gateway to {host}:{port}"))?;
    let address = listener.local_addr()?;
    println!("Gateway API listening at http://{address}");
    io::stdout().flush()?;
    serve(listener, state, shutdown_signal()).await
}

pub fn selected_profile_name(profile_root: &Path) -> Option<String> {
    let profiles_dir = profile_root.parent()?;
    if profiles_dir.file_name()?.to_str()? != "profiles" {
        return None;
    }
    profile_root.file_name()?.to_str().map(str::to_owned)
}

async fn serve<F>(listener: TcpListener, state: GatewayState, shutdown: F) -> Result<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    axum::serve(listener, router(state))
        .with_graceful_shutdown(shutdown)
        .await
        .context("serve API gateway")
}

fn router(state: GatewayState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/v1/health", get(health))
        .route("/v1/models", get(models))
        .with_state(state)
}

async fn health() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "platform": "hermes-agent",
        "version": VERSION,
    }))
}

async fn models(State(state): State<GatewayState>, headers: HeaderMap) -> Response {
    if !authorized(&headers, &state.api_key) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "error": {
                    "message": "Invalid gateway API key (API_SERVER_KEY)",
                    "type": "gateway_auth_error",
                    "code": "gateway_auth_failed",
                }
            })),
        )
            .into_response();
    }
    let model_name = state.model_name.as_ref();
    let created = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    Json(json!({
        "object": "list",
        "data": [{
            "id": model_name,
            "object": "model",
            "created": created,
            "owned_by": "hermes",
            "permission": [],
            "root": model_name,
            "parent": null,
        }],
    }))
    .into_response()
}

fn authorized(headers: &HeaderMap, expected: &str) -> bool {
    let Some(header) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let Some(token) = header.strip_prefix("Bearer ") else {
        return false;
    };
    bool::from(token.trim().as_bytes().ct_eq(expected.as_bytes()))
}

fn has_usable_api_key(value: &str) -> bool {
    let key = value.trim();
    if key.chars().count() < 16
        || matches!(
            key.to_ascii_lowercase().as_str(),
            "*" | "**"
                | "***"
                | "changeme"
                | "your_api_key"
                | "your_api_key_here"
                | "your-api-key"
                | "placeholder"
                | "example"
                | "dummy"
                | "null"
                | "none"
        )
    {
        return false;
    }
    let lowered = key.to_ascii_lowercase();
    if lowered.starts_with("your_") && lowered.ends_with("_here") {
        return false;
    }
    for prefix in ["sk-", "ghp_", "hf_"] {
        if let Some(tail) = lowered.strip_prefix(prefix)
            && !tail.is_empty()
            && tail.chars().all(|ch| ch == 'x')
        {
            return false;
        }
    }
    let compact: String = lowered
        .chars()
        .filter(|ch| !matches!(ch, ' ' | '-' | '_'))
        .collect();
    if compact.is_empty() || compact.chars().all(|ch| ch == 'x') {
        return false;
    }
    let authorization = format!("Bearer {key}");
    HeaderValue::from_str(&authorization)
        .ok()
        .and_then(|value| value.to_str().ok().map(str::to_owned))
        .is_some_and(|value| value == authorization)
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}

#[cfg(test)]
mod tests {
    use super::{has_usable_api_key, resolve_model_name};

    #[test]
    fn gateway_key_must_be_present_strong_and_non_placeholder() {
        assert!(has_usable_api_key("synthetic-gateway-key-32-characters"));
        assert!(!has_usable_api_key(""));
        assert!(!has_usable_api_key("too-short"));
        assert!(!has_usable_api_key("placeholder"));
        assert!(!has_usable_api_key("your_api_server_secret_here"));
        assert!(!has_usable_api_key("xxxxxxxxxxxxxxxx"));
        assert!(!has_usable_api_key("sk-xxxxxxxxxxxxxxxx"));
        assert!(!has_usable_api_key("synthetic-gateway-key-é"));
        assert!(!has_usable_api_key("synthetic-gateway-key\nwith-newline"));
    }

    #[test]
    fn advertised_model_uses_override_then_selected_profile_then_default() {
        assert_eq!(
            resolve_model_name(Some("coder"), Some(" operator-model ")),
            "operator-model"
        );
        assert_eq!(resolve_model_name(Some("coder"), None), "coder");
        assert_eq!(resolve_model_name(Some("default"), None), "hermes-agent");
    }
}

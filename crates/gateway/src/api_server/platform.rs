//! The `api_server` platform: upstream treats the OpenAI-compatible server as a platform
//! (`gateway/platforms/api_server.py`). The HTTP listener itself is still driven by
//! [`super::run`]; this adapter carries the platform identity, capabilities and the
//! "no outbound send" contract so the registry can describe it.

use async_trait::async_trait;
use serde_json::Value;

use crate::platform::{
    Platform, PlatformCapabilities, PlatformConfig, PlatformId, SendErrorKind, SendResult,
};
use crate::registry::{PlatformEntry, PlatformSource};

pub struct ApiServerPlatform;

#[async_trait]
impl Platform for ApiServerPlatform {
    fn id(&self) -> PlatformId {
        PlatformId::api_server()
    }

    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities {
            supports_media: true,
            ..PlatformCapabilities::default()
        }
    }

    async fn connect(&self) -> anyhow::Result<bool> {
        // Listener lifecycle is owned by `api_server::run` for now.
        Ok(true)
    }

    async fn disconnect(&self) -> anyhow::Result<()> {
        Ok(())
    }

    async fn send(&self, _: &str, _: &str, _: Option<&str>, _: Option<&Value>) -> SendResult {
        // Upstream: "API server uses HTTP request/response, not send()".
        SendResult::failed(
            "API server uses HTTP request/response, not send()",
            SendErrorKind::Forbidden,
        )
    }
}

pub fn entry() -> PlatformEntry {
    PlatformEntry::new(
        "api_server",
        "API Server",
        PlatformSource::Builtin,
        &[],
        |_: &PlatformConfig| Some(Box::new(ApiServerPlatform)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn send_is_refused_like_upstream() {
        let result = ApiServerPlatform.send("c", "hi", None, None).await;
        assert!(!result.success);
        assert_eq!(result.error_kind, Some(SendErrorKind::Forbidden));
    }
}

//! Prompt-caching request policy for the Messages adapter.
//!
//! Mirrors upstream `agent/prompt_caching.py` (`apply_anthropic_cache_control`,
//! `build_prompt_cache_plan`, `effective_cache_ttl`) and
//! `agent_runtime_helpers.anthropic_prompt_cache_policy` for the `anthropic_messages` transport,
//! where the native layout puts markers on inner content blocks.

use hermes_config::model::{CacheTtl, CacheTtlCeilings};
use hermes_contracts::Message;
use reqwest::Url;
use serde_json::{Value, json};

/// Breakpoints Anthropic accepts per request.
const BREAKPOINTS: usize = 4;

/// The block that carries a history message's breakpoint in the converted request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Carrier {
    pub message: usize,
    pub block: usize,
}

/// A resolved caching decision for one destination.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Plan {
    marker: Value,
    /// `api.anthropic.com` accepts a marker on the tools array
    /// (`_direct_native_anthropic_tool_cache_capability`).
    direct_native: bool,
}

fn host_matches(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|rest| rest.ends_with('.'))
}

impl Plan {
    /// `None` when caching is off for this route: the operator disabled it, or the route is
    /// neither native Anthropic, a Claude model behind a gateway, nor a MiniMax M2 endpoint.
    pub(super) fn resolve(
        setting: CacheTtl,
        endpoint: &Url,
        model: &str,
        route_ceilings: &CacheTtlCeilings,
    ) -> Option<Self> {
        let host = endpoint.host_str().unwrap_or_default().to_ascii_lowercase();
        let model_lower = model.to_lowercase();
        let native = host == "api.anthropic.com";
        let minimax =
            host_matches(&host, "api.minimax.io") || host_matches(&host, "api.minimaxi.com");
        // MiniMax-M3 caches server-side; checked before the native return as upstream does.
        if minimax && model_lower.contains("minimax-m3") {
            return None;
        }
        let supported = native || model_lower.contains("claude") || minimax;
        if !supported {
            return None;
        }
        let one_hour = match setting {
            CacheTtl::Disabled => return None,
            // `auto` starts every session on 5m; the idle upgrade to 1h is not ported.
            CacheTtl::Auto | CacheTtl::FiveMinutes => false,
            // Qwen routes keep a five-minute context cache only (`effective_cache_ttl`).
            CacheTtl::OneHour => !model_lower.contains("qwen"),
        };
        // Python's route_ttl_ceiling checks a named provider override before the route's
        // inferred provider. This adapter has only the endpoint URL, so use its canonical
        // provider label followed by the literal hostname.
        let route_name = if native {
            "anthropic"
        } else if minimax {
            "minimax"
        } else {
            host.as_str()
        };
        let ceiling = route_ceilings
            .get(route_name)
            .or_else(|| route_ceilings.get(&host));
        let one_hour = one_hour && !matches!(ceiling, Some(Some(CacheTtl::FiveMinutes)));
        let marker = if one_hour {
            json!({"type": "ephemeral", "ttl": "1h"})
        } else {
            json!({"type": "ephemeral"})
        };
        Some(Self {
            marker,
            direct_native: native,
        })
    }

    /// Place the breakpoints on a built request body (`messages`, `system`, `tools`).
    pub(super) fn decorate(&self, body: &mut Value, history: &[Message], carriers: &[Carrier]) {
        let has_tools = body["tools"]
            .as_array()
            .is_some_and(|tools| !tools.is_empty());
        if self.direct_native && has_tools {
            // Tool-cache layout: no static system prefix exists here, so the budget goes to the
            // last tool and the last two completed transactions.
            if let Some(last) = body["tools"]
                .as_array_mut()
                .and_then(|tools| tools.last_mut())
            {
                last["cache_control"] = self.marker.clone();
            }
            let endpoints = completed_endpoints(history);
            let skip = endpoints.len().saturating_sub(2);
            for index in &endpoints[skip..] {
                self.mark(body, carriers[*index]);
            }
            return;
        }
        let mut used = 0;
        if let Some(system) = body["system"].as_str().map(str::to_owned) {
            used = 1;
            if !system.is_empty() {
                body["system"] =
                    json!([{"type": "text", "text": system, "cache_control": self.marker}]);
            }
        }
        let skip = history.len().saturating_sub(BREAKPOINTS - used);
        for carrier in &carriers[skip..] {
            self.mark(body, *carrier);
        }
    }

    fn mark(&self, body: &mut Value, carrier: Carrier) {
        let message = &mut body["messages"][carrier.message];
        if let Some(text) = message["content"].as_str().map(str::to_owned) {
            message["content"] = json!([{"type": "text", "text": text}]);
        }
        message["content"][carrier.block]["cache_control"] = self.marker.clone();
    }
}

fn tool_run_end(history: &[Message], start: usize) -> usize {
    let mut end = start;
    while matches!(history.get(end), Some(Message::Tool { .. })) {
        end += 1;
    }
    end
}

/// Ends of completed tool runs and ordinary turns (`_completed_transaction_endpoint_indexes`).
fn completed_endpoints(history: &[Message]) -> Vec<usize> {
    let mut endpoints = Vec::new();
    let mut index = 0;
    while index < history.len() {
        match &history[index] {
            Message::AssistantToolCalls { calls, .. } if !calls.is_empty() => {
                let end = tool_run_end(history, index + 1);
                if end > index + 1 {
                    endpoints.push(end - 1);
                }
                index = end;
            }
            Message::Tool { .. } => index = tool_run_end(history, index),
            message => {
                let open = match message {
                    Message::User { .. } => index + 1 < history.len(),
                    Message::Assistant { content, .. } => content.is_empty(),
                    Message::AssistantToolCalls { content, .. } => {
                        content.as_deref().is_none_or(str::is_empty)
                    }
                    Message::Tool { .. } => false,
                };
                if !open {
                    endpoints.push(index);
                }
                index += 1;
            }
        }
    }
    endpoints
}

//! `hermes usage` — account rate-limit windows, plus a local token/cost report under `--local`.
//!
//! Ports upstream `hermes_cli/subcommands/usage.py`: the configured (or `--provider`) account's
//! quota windows and credits, `--json` for scripting, and exit 1 when nothing could be fetched.
//! The local `--local` view keeps the aggregate session counters and per-model ledger that the
//! earlier port exposed under the bare command. Codex/Anthropic OAuth fetches remain gaps.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::Utc;
use hermes_config::credentials;
use hermes_config::model::ModelConfig;
use hermes_sqlite::UsageSummary;
use reqwest::Client;
use serde_json::{Value, json};

use crate::profiles;

/// One account quota window.
#[derive(Clone, Debug)]
struct Window {
    label: String,
    used_percent: Option<f64>,
    reset_at: Option<String>,
    detail: Option<String>,
}

/// A fetched account snapshot.
#[derive(Clone, Debug)]
struct Snapshot {
    provider: String,
    source: String,
    title: String,
    plan: Option<String>,
    fetched_at: String,
    windows: Vec<Window>,
    details: Vec<String>,
    unavailable_reason: Option<String>,
}

/// Fetch and print the account view. Returns the process exit code (0 success, 1 unavailable).
pub async fn run_account(root: &Path, requested: Option<&str>, json_output: bool) -> Result<i32> {
    let config =
        ModelConfig::parse(&profiles::read_config(root)?).context("read profile model settings")?;
    let provider = requested
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_ascii_lowercase)
        .or_else(|| {
            config
                .provider
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_ascii_lowercase)
        })
        .unwrap_or_else(|| "auto".to_owned());

    let fetched = match provider.as_str() {
        "openrouter" | "or" => fetch_openrouter(root, &config).await,
        "openai-codex" | "codex" => Err("OAuth account usage is not ported yet".to_owned()),
        "anthropic" | "claude" | "claude-code" | "claude-oauth" => {
            Err("OAuth account usage is not ported yet".to_owned())
        }
        _ => Err("the provider has no usage endpoint".to_owned()),
    };

    let snapshot = match fetched {
        Ok(Some(snapshot)) => snapshot,
        Ok(None) => {
            eprintln!(
                "No account usage available for provider '{provider}': no credential is configured for it."
            );
            return Ok(1);
        }
        Err(reason) => {
            eprintln!("No account usage available for provider '{provider}': {reason}.");
            return Ok(1);
        }
    };

    if json_output {
        println!(
            "{}",
            serde_json::to_string_pretty(&snapshot_document(&snapshot))?
        );
    } else {
        for line in render_lines(&snapshot) {
            println!("{line}");
        }
    }
    Ok(0)
}

fn snapshot_document(snapshot: &Snapshot) -> Value {
    json!({
        "provider": snapshot.provider,
        "source": snapshot.source,
        "title": snapshot.title,
        "plan": snapshot.plan,
        "fetched_at": snapshot.fetched_at,
        "windows": snapshot.windows.iter().map(|window| json!({
            "label": window.label,
            "used_percent": window.used_percent,
            "resets_at": window.reset_at,
            "detail": window.detail,
        })).collect::<Vec<_>>(),
        "details": snapshot.details,
        "unavailable_reason": snapshot.unavailable_reason,
    })
}

fn render_lines(snapshot: &Snapshot) -> Vec<String> {
    let plan = snapshot
        .plan
        .as_deref()
        .map(|plan| format!(" ({plan})"))
        .unwrap_or_default();
    let mut lines = vec![
        format!("\u{1f4c8} {}", snapshot.title),
        format!("Provider: {}{plan}", snapshot.provider),
    ];
    for window in &snapshot.windows {
        let mut line = match window.used_percent {
            None => format!("{}: unavailable", window.label),
            Some(used) => format!(
                "{}: {}% remaining ({}% used)",
                window.label,
                (100.0 - used).round().max(0.0),
                used.round().max(0.0)
            ),
        };
        if let Some(reset) = &window.reset_at {
            line.push_str(&format!(" \u{2022} resets {}", reset_phrase(reset)));
        } else if let Some(detail) = &window.detail {
            line.push_str(&format!(" \u{2022} {detail}"));
        }
        lines.push(line);
    }
    lines.extend(snapshot.details.iter().cloned());
    if let Some(reason) = &snapshot.unavailable_reason {
        lines.push(format!("Unavailable: {reason}"));
    }
    lines
}

/// `resets in 23h` (no wall-clock stamp, as upstream's CLI block does).
fn reset_phrase(reset: &str) -> String {
    let Ok(at) = chrono::DateTime::parse_from_rfc3339(reset) else {
        return reset.to_owned();
    };
    let seconds = (at.with_timezone(&Utc) - Utc::now()).num_seconds();
    if seconds <= 0 {
        return "now".to_owned();
    }
    let minutes = seconds / 60;
    let hours = minutes / 60;
    if hours >= 24 {
        format!("in {}d {}h", hours / 24, hours % 24)
    } else if hours > 0 {
        format!("in {hours}h {}m", minutes % 60)
    } else {
        format!("in {minutes}m")
    }
}

/// OpenRouter credits and API-key quota, using the profile credential or the pooled key.
async fn fetch_openrouter(root: &Path, config: &ModelConfig) -> Result<Option<Snapshot>, String> {
    let token =
        credentials::secret("OPENROUTER_API_KEY").or_else(|| pool_token(root, "openrouter"));
    let Some(token) = token else {
        return Ok(None);
    };
    let configured_for_openrouter = config
        .provider
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .is_none_or(|provider| matches!(provider.as_str(), "openrouter" | "or"));
    let base = config
        .base_url
        .as_deref()
        .filter(|_| configured_for_openrouter)
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(str::to_owned)
        .or_else(|| credentials::secret("OPENROUTER_BASE_URL"))
        .unwrap_or_else(|| "https://openrouter.ai/api/v1".to_owned())
        .trim_end_matches('/')
        .to_owned();
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|error| format!("the fetch failed: {}", error_class(&error)))?;
    let credits = get_json(&client, &format!("{base}/credits"), &token).await?;
    let key = get_json(&client, &format!("{base}/key"), &token)
        .await
        .unwrap_or_else(|_| json!({}));
    let credits_data = credits.get("data").cloned().unwrap_or_else(|| json!({}));
    let key_data = key.get("data").cloned().unwrap_or_else(|| json!({}));
    let total_credits = number(&credits_data, "total_credits").unwrap_or(0.0);
    let total_usage = number(&credits_data, "total_usage").unwrap_or(0.0);
    let balance = (total_credits - total_usage).max(0.0);
    let mut details = vec![format!("Credits balance: ${balance:.2}")];

    let mut windows = Vec::new();
    let limit = number(&key_data, "limit");
    let remaining = number(&key_data, "limit_remaining");
    if let (Some(limit), Some(remaining)) = (limit, remaining)
        && limit > 0.0
        && (0.0..=limit).contains(&remaining)
    {
        let reset = key_data
            .get("limit_reset")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|reset| !reset.is_empty())
            .map(str::to_owned);
        let mut detail_parts = vec![format!("${remaining:.2} of ${limit:.2} remaining")];
        if let Some(reset) = &reset {
            detail_parts.push(format!("resets {reset}"));
        }
        windows.push(Window {
            label: "API key quota".to_owned(),
            used_percent: Some((limit - remaining) / limit * 100.0),
            reset_at: None,
            detail: Some(detail_parts.join(" \u{2022} ")),
        });
    }

    if let Some(usage) = number(&key_data, "usage") {
        let mut usage_parts = vec![format!("API key usage: ${usage:.2} total")];
        for (key, label) in [
            ("usage_daily", "today"),
            ("usage_weekly", "this week"),
            ("usage_monthly", "this month"),
        ] {
            if let Some(value) = number(&key_data, key).filter(|value| *value > 0.0) {
                usage_parts.push(format!("${value:.2} {label}"));
            }
        }
        details.push(usage_parts.join(" \u{2022} "));
    }

    Ok(Some(Snapshot {
        provider: "openrouter".to_owned(),
        source: "credits_api".to_owned(),
        title: "Account limits".to_owned(),
        plan: None,
        fetched_at: Utc::now().to_rfc3339(),
        windows,
        details,
        unavailable_reason: None,
    }))
}

async fn get_json(client: &Client, url: &str, token: &str) -> Result<Value, String> {
    let response = client
        .get(url)
        .bearer_auth(token)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|error| format!("the fetch failed: {}", error_class(&error)))?;
    if !response.status().is_success() {
        let status = response.status();
        return Err(format!(
            "the fetch failed: HTTP {} {}",
            status.as_u16(),
            status.canonical_reason().unwrap_or("")
        )
        .trim_end()
        .to_owned());
    }
    response
        .json::<Value>()
        .await
        .map_err(|error| format!("the fetch failed: {}", error_class(&error)))
}

fn error_class(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "TimeoutError"
    } else if error.is_connect() {
        "ConnectError"
    } else {
        "FetchError"
    }
}

fn number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(|value| match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    })
}

/// The first usable token in the profile's `auth.json` credential pool.
fn pool_token(root: &Path, provider: &str) -> Option<String> {
    let text = std::fs::read_to_string(root.join("auth.json")).ok()?;
    let store: Value = serde_json::from_str(&text).ok()?;
    let entries = store
        .get("credential_pool")
        .and_then(Value::as_object)
        .and_then(|pool| pool.get(provider))
        .and_then(Value::as_array)?;
    let mut entries = entries.iter().collect::<Vec<_>>();
    entries.sort_by_key(|entry| entry.get("priority").and_then(Value::as_i64).unwrap_or(0));
    entries.into_iter().find_map(|entry| {
        entry
            .get("access_token")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|token| !token.is_empty())
            .map(str::to_owned)
    })
}

/// The local token/cost report (`hermes usage --local`).
pub fn run_local(root: &Path, summary: &UsageSummary, json_output: bool) -> Result<()> {
    if json_output {
        let models = summary
            .models
            .iter()
            .map(|model| {
                json!({
                    "model": model.model,
                    "provider": model.provider,
                    "api_calls": model.api_calls,
                    "input_tokens": model.input_tokens,
                    "output_tokens": model.output_tokens,
                    "cache_read_tokens": model.cache_read_tokens,
                    "cache_write_tokens": model.cache_write_tokens,
                    "reasoning_tokens": model.reasoning_tokens,
                    "estimated_cost_usd": model.estimated_cost_usd
                })
            })
            .collect::<Vec<_>>();
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "profile": root.display().to_string(),
                "sessions": summary.sessions,
                "api_calls": summary.api_calls,
                "input_tokens": summary.input_tokens,
                "output_tokens": summary.output_tokens,
                "cache_read_tokens": summary.cache_read_tokens,
                "cache_write_tokens": summary.cache_write_tokens,
                "reasoning_tokens": summary.reasoning_tokens,
                "estimated_cost_usd": summary.estimated_cost_usd,
                "models": models
            }))?
        );
        return Ok(());
    }

    println!("Usage summary ({})", root.display());
    println!("  Sessions:        {}", summary.sessions);
    println!("  API calls:       {}", summary.api_calls);
    println!(
        "  Tokens:          input={} output={} cache_read={} cache_write={} reasoning={}",
        summary.input_tokens,
        summary.output_tokens,
        summary.cache_read_tokens,
        summary.cache_write_tokens,
        summary.reasoning_tokens
    );
    println!("  Estimated cost:  ${:.4}", summary.estimated_cost_usd);
    if summary.models.is_empty() {
        println!("  No per-model usage recorded.");
    } else {
        println!("\nBy model:");
        for model in &summary.models {
            println!(
                "  {} ({})  calls={}  input={} output={} cache_read={} cache_write={}  cost=${:.4}",
                model.model,
                if model.provider.is_empty() {
                    "unknown"
                } else {
                    model.provider.as_str()
                },
                model.api_calls,
                model.input_tokens,
                model.output_tokens,
                model.cache_read_tokens,
                model.cache_write_tokens,
                model.estimated_cost_usd
            );
        }
    }
    Ok(())
}

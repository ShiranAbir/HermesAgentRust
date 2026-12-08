//! `hermes webhook` — manage dynamic webhook subscriptions stored in the profile home.
//!
//! Ports the local store slice of upstream `hermes_cli/webhook.py`: subscribe/update, list and
//! remove routes in `webhook_subscriptions.json` (0600, atomic), with the upstream name,
//! delivery-mode and secret rules. Gateway reception, signature verification, `test` POSTs,
//! route-profile existence checks and cron-job reference resolution remain gaps.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;
use std::time::SystemTime;

use anyhow::{Context, Result};
use hermes_config::document as doc;
use hermes_tools::profile_config::read_config;
use regex::Regex;
use serde_json::{Map, Value, json};

const SUBSCRIPTIONS_FILE: &str = "webhook_subscriptions.json";

fn name_pattern() -> &'static Regex {
    static NAME: OnceLock<Regex> = OnceLock::new();
    NAME.get_or_init(|| {
        Regex::new(r"^[a-z0-9][a-z0-9_-]*$").expect("webhook name pattern is valid")
    })
}

fn subscriptions_path(root: &Path) -> std::path::PathBuf {
    root.join(SUBSCRIPTIONS_FILE)
}

fn load_subscriptions(root: &Path) -> BTreeMap<String, Value> {
    let Ok(text) = fs::read_to_string(subscriptions_path(root)) else {
        return BTreeMap::new();
    };
    let Ok(data) = serde_json::from_str::<Value>(&text) else {
        return BTreeMap::new();
    };
    let Some(object) = data.as_object() else {
        return BTreeMap::new();
    };
    object
        .iter()
        .filter(|(_, route)| route.is_object())
        .map(|(name, route)| (name.clone(), route.clone()))
        .collect()
}

fn save_subscriptions(root: &Path, subscriptions: &BTreeMap<String, Value>) -> Result<()> {
    let object = subscriptions
        .iter()
        .map(|(name, route)| (name.clone(), route.clone()))
        .collect::<Map<_, _>>();
    let text = serde_json::to_string_pretty(&Value::Object(object))? + "\n";
    let mut temporary = tempfile::NamedTempFile::new_in(root)?;
    std::io::Write::write_all(&mut temporary, text.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temporary
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    temporary
        .persist(subscriptions_path(root))
        .context("write webhook subscriptions")?;
    Ok(())
}

fn webhook_config(root: &Path) -> Option<Value> {
    let source = read_config(root).ok()?;
    let config = doc::parse_document(&source).ok()?;
    doc::get_path(&config, "platforms.webhook")
        .ok()
        .flatten()
        .cloned()
}

fn setup_hint(root: &Path) -> String {
    format!(
        "\n  Webhook platform is not enabled. To set it up:\n\n  1. Run the gateway setup wizard:\n     hermes gateway setup\n\n  2. Or manually add to {}/config.yaml:\n     platforms:\n       webhook:\n         enabled: true\n         extra:\n           port: 8644\n           secret: \"your-global-hmac-secret\"\n\n  3. Or set environment variables in {}/.env:\n     WEBHOOK_ENABLED=true\n     WEBHOOK_PORT=8644\n     WEBHOOK_SECRET=your-global-secret\n\n  Then start the gateway: hermes gateway run\n",
        root.display(),
        root.display()
    )
}

fn enabled(root: &Path) -> bool {
    webhook_config(root)
        .and_then(|webhook| webhook.get("enabled").and_then(Value::as_bool))
        .unwrap_or(false)
}

fn base_url(root: &Path) -> String {
    let extra = webhook_config(root)
        .and_then(|webhook| webhook.get("extra").cloned())
        .unwrap_or(Value::Null);
    let host = extra
        .get("host")
        .and_then(Value::as_str)
        .filter(|host| !host.is_empty() && *host != "0.0.0.0" && *host != "::")
        .unwrap_or("localhost");
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    let port = extra.get("port").and_then(Value::as_u64).unwrap_or(8644);
    format!("http://{host}:{port}")
}

fn route_url(root: &Path, name: &str, route: &Value) -> String {
    let profile = route
        .get("profile")
        .and_then(Value::as_str)
        .unwrap_or("default");
    let prefix = if profile == "default" {
        String::new()
    } else {
        format!("/p/{profile}")
    };
    format!("{}{prefix}/webhooks/{name}", base_url(root))
}

fn masked_secret(secret: &str) -> String {
    if secret.chars().count() <= 8 {
        return "****".to_owned();
    }
    let prefix = secret.chars().take(4).collect::<String>();
    let suffix = secret
        .chars()
        .rev()
        .take(4)
        .collect::<String>()
        .chars()
        .rev()
        .collect::<String>();
    format!("{prefix}...{suffix}")
}

fn generate_secret() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn split_list(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(str::to_owned)
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub fn subscribe(
    root: &Path,
    name: &str,
    prompt: &str,
    events: &str,
    description: &str,
    skills: &str,
    deliver: &str,
    deliver_chat_id: &str,
    secret: &str,
    signature: Option<String>,
    route_profile: Option<String>,
    deliver_only: bool,
    mirror_to_session: bool,
    script: &str,
    cron_job: &str,
) -> Result<i32> {
    if !enabled(root) {
        println!("{}", setup_hint(root));
        return Ok(1);
    }

    let name = name.trim().to_lowercase().replace(' ', "-");
    if !name_pattern().is_match(&name) {
        println!(
            "Error: Invalid name '{name}'. Use lowercase alphanumeric with hyphens/underscores."
        );
        return Ok(1);
    }
    if deliver_only && !cron_job.trim().is_empty() {
        println!(
            "Error: --deliver-only and --cron-job are mutually exclusive. --deliver-only pushes the rendered template as a message; --cron-job fires an existing cron job (which handles its own delivery)."
        );
        return Ok(1);
    }
    if deliver_only && (deliver.is_empty() || deliver == "log") {
        println!(
            "Error: --deliver-only requires --deliver to be a real target (telegram, discord, slack, github_comment, etc.) \u{2014} not 'log'."
        );
        return Ok(1);
    }

    let mut subscriptions = load_subscriptions(root);
    let existing = subscriptions.get(&name).cloned();
    let is_update = existing.is_some();
    let existing = existing.unwrap_or(Value::Null);
    let profile = route_profile.unwrap_or_else(|| {
        existing
            .get("profile")
            .and_then(Value::as_str)
            .unwrap_or("default")
            .to_owned()
    });
    let profile_changed = is_update
        && existing
            .get("profile")
            .and_then(Value::as_str)
            .unwrap_or("default")
            != profile;
    let existing_secret = existing.get("secret").and_then(Value::as_str).unwrap_or("");
    if profile_changed && !secret.is_empty() && secret == existing_secret {
        println!(
            "Error: Rebinding a webhook route requires a new HMAC secret. Omit --secret to generate one automatically, or provide a different secret."
        );
        return Ok(1);
    }
    let secret = if !secret.is_empty() {
        secret.to_owned()
    } else if profile_changed {
        generate_secret()
    } else if !existing_secret.is_empty() {
        existing_secret.to_owned()
    } else {
        generate_secret()
    };
    let signature = match signature {
        Some(signature) => Some(Value::String(signature)),
        None if is_update => existing.get("signature").cloned(),
        None => Some(Value::String("generic".to_owned())),
    };
    let created_at = chrono::DateTime::<chrono::Utc>::from(SystemTime::now())
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);

    let mut route = Map::new();
    route.insert(
        "description".to_owned(),
        Value::String(if description.trim().is_empty() {
            format!("Agent-created subscription: {name}")
        } else {
            description.trim().to_owned()
        }),
    );
    route.insert(
        "events".to_owned(),
        Value::Array(split_list(events).into_iter().map(Value::String).collect()),
    );
    route.insert("secret".to_owned(), Value::String(secret.clone()));
    route.insert("prompt".to_owned(), Value::String(prompt.to_owned()));
    route.insert(
        "skills".to_owned(),
        Value::Array(split_list(skills).into_iter().map(Value::String).collect()),
    );
    route.insert(
        "deliver".to_owned(),
        Value::String(if deliver.is_empty() {
            "log".to_owned()
        } else {
            deliver.to_owned()
        }),
    );
    route.insert("profile".to_owned(), Value::String(profile.clone()));
    if let Some(signature) = signature {
        route.insert("signature".to_owned(), signature);
    }
    if is_update && let Some(enabled) = existing.get("enabled") {
        route.insert("enabled".to_owned(), enabled.clone());
    }
    route.insert("created_at".to_owned(), Value::String(created_at));
    if deliver_only {
        route.insert("deliver_only".to_owned(), Value::Bool(true));
    }
    if mirror_to_session {
        route.insert("mirror_to_session".to_owned(), Value::Bool(true));
    }
    let cron_job = cron_job.trim();
    if !cron_job.is_empty() {
        route.insert("cron_job".to_owned(), Value::String(cron_job.to_owned()));
    }
    let script = script.trim();
    if !script.is_empty() {
        route.insert("script".to_owned(), Value::String(script.to_owned()));
    }
    if !deliver_chat_id.trim().is_empty() {
        route.insert(
            "deliver_extra".to_owned(),
            json!({"chat_id": deliver_chat_id.trim()}),
        );
    }
    let route = Value::Object(route);
    subscriptions.insert(name.clone(), route.clone());
    save_subscriptions(root, &subscriptions)?;

    println!(
        "\n  {} webhook subscription: {name}",
        if is_update { "Updated" } else { "Created" }
    );
    println!("  URL:    {}", route_url(root, &name, &route));
    println!("  Profile: {profile}");
    println!(
        "  Secret: {} (full value in {}/{SUBSCRIPTIONS_FILE})",
        masked_secret(&secret),
        root.display()
    );
    println!(
        "  Events: {}",
        route["events"]
            .as_array()
            .map(|events| {
                events
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .filter(|events| !events.is_empty())
            .unwrap_or_else(|| "(all)".to_owned())
    );
    println!(
        "  Signature: {}",
        route
            .get("signature")
            .and_then(Value::as_str)
            .unwrap_or("any supported scheme (unpinned)")
    );
    println!(
        "  Deliver: {}",
        route
            .get("deliver")
            .and_then(Value::as_str)
            .unwrap_or("log")
    );
    if deliver_only {
        println!("  Mode: direct delivery (no agent, zero LLM cost)");
    }
    if mirror_to_session {
        println!("  Replies: each delivery is mirrored into the target chat's session");
    }
    if route.get("cron_job").is_some() {
        println!(
            "  Mode: cron-job trigger \u{2014} fires job '{}' on each event",
            route["cron_job"].as_str().unwrap_or_default()
        );
    }
    if !prompt.is_empty() {
        let preview = prompt.chars().take(80).collect::<String>();
        let suffix = if prompt.chars().count() > 80 {
            "..."
        } else {
            ""
        };
        println!(
            "  {}: {preview}{suffix}",
            if deliver_only { "Message" } else { "Prompt" }
        );
    }
    if let Some(script) = route.get("script").and_then(Value::as_str) {
        println!("  Script: {script}");
    }
    println!("\n  Configure your service to POST to the URL above.");
    println!("  Use the route's stored secret for HMAC-SHA256 signature validation.");
    println!("  The gateway must be running to receive events (hermes gateway run).\n");
    Ok(0)
}

pub fn list(root: &Path) -> Result<i32> {
    if !enabled(root) {
        println!("{}", setup_hint(root));
        return Ok(1);
    }
    let subscriptions = load_subscriptions(root);
    if subscriptions.is_empty() {
        println!("  No dynamic webhook subscriptions.");
        println!("  Create one with: hermes webhook subscribe <name>");
        return Ok(0);
    }
    println!("\n  {} webhook subscription(s):\n", subscriptions.len());
    for (name, route) in subscriptions {
        let events = route
            .get("events")
            .and_then(Value::as_array)
            .map(|events| {
                events
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .filter(|events| !events.is_empty())
            .unwrap_or_else(|| "(all)".to_owned());
        let mut deliver = route
            .get("deliver")
            .and_then(Value::as_str)
            .unwrap_or("log")
            .to_owned();
        if route
            .get("deliver_only")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            deliver.push_str(" (direct \u{2014} no agent)");
        }
        if let Some(job) = route.get("cron_job").and_then(Value::as_str) {
            deliver = format!("cron job '{job}'");
        }
        let description = route
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("");
        let profile = route
            .get("profile")
            .and_then(Value::as_str)
            .unwrap_or("default");
        println!("  \u{25c6} {name}");
        if !description.is_empty() {
            println!("    {description}");
        }
        println!("    URL:     {}", route_url(root, &name, &route));
        println!("    Profile: {profile}");
        println!("    Events:  {events}");
        println!("    Deliver: {deliver}");
        if let Some(script) = route.get("script").and_then(Value::as_str) {
            println!("    Script:  {script}");
        }
        println!();
    }
    Ok(0)
}

pub fn remove(root: &Path, name: &str) -> Result<i32> {
    if !enabled(root) {
        println!("{}", setup_hint(root));
        return Ok(1);
    }
    let name = name.trim().to_lowercase();
    let mut subscriptions = load_subscriptions(root);
    if subscriptions.remove(&name).is_none() {
        println!("  No subscription named '{name}'.");
        println!("  Note: Static routes from config.yaml cannot be removed here.");
        return Ok(1);
    }
    save_subscriptions(root, &subscriptions)?;
    println!("  Removed webhook subscription: {name}");
    Ok(0)
}

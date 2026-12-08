//! `hermes auth` — inspect pooled provider credentials without exposing secrets.
//!
//! Ports the read-only `list`/`status` slice of upstream `hermes_cli/auth.py`: the profile
//! `auth.json` store's per-provider state and credential pool, printing only non-secret labels,
//! types, account identifiers and priorities; `add` (API key), `remove`, `reset`, `priority` and
//! `logout` edit the store atomically. OAuth add/refresh flows remain gaps.

use std::fs;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use hermes_config::document as doc;
use hermes_tools::profile_config::read_config;
use serde_json::Value;

fn store(root: &Path) -> Result<Option<Value>> {
    let path = root.join("auth.json");
    match fs::read_to_string(&path) {
        Ok(text) => Ok(Some(
            serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()))?,
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).context("read auth.json"),
    }
}

fn save(root: &Path, store: &Value) -> Result<()> {
    let path = root.join("auth.json");
    let mut temporary = tempfile::NamedTempFile::new_in(root)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = temporary
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    serde_json::to_writer_pretty(&mut temporary, store)?;
    temporary.as_file_mut().write_all(b"\n")?;
    temporary.persist(&path).context("write auth.json")?;
    Ok(())
}

fn mutable_store(root: &Path) -> Result<Value> {
    store(root)?.ok_or_else(|| anyhow::anyhow!("no stored credentials"))
}

fn canonical_provider(provider: &str) -> Option<&'static str> {
    hermes_providers::profiles::ALL
        .iter()
        .find(|profile| profile.name == provider || profile.aliases.contains(&provider))
        .map(|profile| profile.name)
}

fn provider_base_url(provider: &str) -> String {
    hermes_providers::profiles::ALL
        .iter()
        .find(|profile| profile.name == provider || profile.aliases.contains(&provider))
        .map(|profile| profile.base_url.to_owned())
        .unwrap_or_default()
}

/// Add an API-key credential to a provider's pool. OAuth logins are not ported.
pub fn add(
    root: &Path,
    provider: &str,
    auth_type: Option<&str>,
    label: Option<&str>,
    requested_priority: Option<i64>,
    api_key: Option<&str>,
) -> Result<()> {
    let auth_type = auth_type.unwrap_or("api-key").trim().to_ascii_lowercase();
    if auth_type == "oauth" {
        bail!("`auth add --type oauth` is not ported yet");
    }
    ensure!(
        matches!(auth_type.as_str(), "api-key" | "api_key"),
        "unsupported auth type '{auth_type}'; only api-key is ported"
    );
    ensure!(!provider.trim().is_empty(), "a provider is required");
    let provider = canonical_provider(provider.trim())
        .with_context(|| format!("unknown provider '{provider}'"))?;
    let token = api_key
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .context("no API key provided; pass --api-key")?;
    let mut store = store(root)?.unwrap_or_else(|| serde_json::json!({}));
    let pool = store
        .as_object_mut()
        .context("auth.json must contain an object")?
        .entry("credential_pool")
        .or_insert_with(|| serde_json::json!({}));
    let entries = pool
        .as_object_mut()
        .context("credential_pool must be an object")?
        .entry(provider)
        .or_insert_with(|| serde_json::json!([]));
    let entries = entries
        .as_array_mut()
        .context("credential pool must be an array")?;
    let number = entries.len() + 1;
    let label = label
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("api-key-{number}"));
    let id = uuid::Uuid::new_v4().simple().to_string()[..6].to_owned();
    let next_priority = entries
        .iter()
        .filter_map(|entry| entry.get("priority").and_then(Value::as_i64))
        .max()
        .map_or(0, |priority| priority + 1);
    entries.push(serde_json::json!({
        "provider": provider,
        "id": id,
        "label": label,
        "auth_type": "api_key",
        "priority": next_priority,
        "source": "manual",
        "access_token": token,
        "base_url": provider_base_url(provider),
    }));
    save(root, &store)?;
    println!("Added {provider} credential #{number}: \"{label}\"");
    if let Some(requested) = requested_priority {
        priority(root, provider, &id, requested)?;
    }
    Ok(())
}

/// Refresh one pooled OAuth credential (only the static error paths are ported).
pub fn refresh(root: &Path, provider: &str, target: Option<&str>) -> Result<()> {
    let store = mutable_store(root)?;
    let pool = store
        .get("credential_pool")
        .and_then(Value::as_object)
        .and_then(|pool| pool.get(provider))
        .and_then(Value::as_array)
        .context(format!("no {provider} credentials in the pool"))?;
    if pool.is_empty() {
        bail!("no {provider} credentials in the pool");
    }
    let index = match target.map(str::trim).filter(|target| !target.is_empty()) {
        Some(target) => resolve_target(pool, target)?,
        None if pool.len() == 1 => 0,
        None => bail!(
            "{provider} has {} credentials; pass an index, entry id, or exact label",
            pool.len()
        ),
    };
    let entry = &pool[index];
    let entry_label = label(entry, "label").unwrap_or_else(|| "credential".to_owned());
    let kind = label(entry, "auth_type")
        .or_else(|| label(entry, "type"))
        .unwrap_or_else(|| "api-key".to_owned());
    ensure!(
        kind == "oauth",
        "{provider} credential #{} ({entry_label}) is not a refreshable OAuth credential",
        index + 1
    );
    bail!("OAuth credential refresh is not ported yet")
}

/// Remove one credential-pool entry by zero-based index, id or exact label.
pub fn remove(root: &Path, provider: &str, target: &str) -> Result<()> {
    let mut store = mutable_store(root)?;
    let pool = store
        .get_mut("credential_pool")
        .and_then(Value::as_object_mut)
        .and_then(|pool| pool.get_mut(provider))
        .and_then(Value::as_array_mut)
        .ok_or_else(|| anyhow::anyhow!("no credential pool for '{provider}'"))?;
    let position = target.parse::<usize>().ok();
    let index = match position {
        Some(position) => {
            // The CLI's credential rows are numbered from 1.
            if position == 0 || position > pool.len() {
                bail!("credential index {position} is out of range for '{provider}'");
            }
            position - 1
        }
        None => pool
            .iter()
            .position(|entry| {
                entry.get("label").and_then(Value::as_str) == Some(target)
                    || entry.get("id").and_then(Value::as_str) == Some(target)
            })
            .ok_or_else(|| anyhow::anyhow!("no '{provider}' credential matching '{target}'"))?,
    };
    let removed = pool.remove(index);
    let label = removed
        .get("label")
        .and_then(Value::as_str)
        .unwrap_or("credential");
    let source = removed.get("source").and_then(Value::as_str);
    // Keep priorities dense so the remaining rows read in the same order the pool uses.
    for (position, entry) in pool.iter_mut().enumerate() {
        if let Some(object) = entry.as_object_mut() {
            object.insert("priority".to_owned(), serde_json::json!(position));
        }
    }
    save(root, &store)?;
    println!("Removed {provider} credential #{} ({label})", index + 1);
    if source == Some("env")
        && let Some(key_env) = hermes_providers::profiles::ALL
            .iter()
            .find(|profile| profile.name == provider || profile.aliases.contains(&provider))
            .map(|profile| profile.key_env)
    {
        if crate::config_cmd::unset_env_value(root, key_env)? {
            println!("Removed {key_env} from .env.");
        } else {
            println!("Note: {key_env} was not present in .env.");
        }
    }
    Ok(())
}

/// Remove a provider's stored auth state and its pooled credentials.
pub fn logout(root: &Path, provider: &str) -> Result<()> {
    let mut store = mutable_store(root)?;
    let provider_state = store
        .get_mut("providers")
        .and_then(Value::as_object_mut)
        .and_then(|providers| providers.remove(provider));
    let pooled_state = store
        .get_mut("credential_pool")
        .and_then(Value::as_object_mut)
        .and_then(|pool| pool.remove(provider));
    if provider_state.is_none() && pooled_state.is_none() {
        bail!("no stored credentials for '{provider}'");
    }
    if store
        .get("active_provider")
        .and_then(Value::as_str)
        .is_some_and(|active| active == provider)
        && let Some(object) = store.as_object_mut()
    {
        object.remove("active_provider");
    }
    save(root, &store)?;
    let reset = reset_config_provider(root, provider)?;
    println!("Logged out '{provider}'.");
    if reset {
        if hermes_config::credentials::get("OPENROUTER_API_KEY")
            .is_some_and(|key| !key.trim().is_empty())
        {
            println!("Hermes will use OpenRouter for inference.");
        } else {
            println!("Run `hermes model` or configure an API key to use Hermes.");
        }
    } else {
        println!("Model provider configuration was unchanged.");
    }
    Ok(())
}

/// Reset `model.provider` to auto (and a present base_url to OpenRouter) when it selected the
/// logged-out provider.
fn reset_config_provider(root: &Path, provider: &str) -> Result<bool> {
    let source = read_config(root)?;
    let config = doc::parse_document(&source)?;
    let selected = doc::get_path(&config, "model.provider")
        .ok()
        .flatten()
        .and_then(Value::as_str)
        .map(str::trim);
    if selected != Some(provider) {
        return Ok(false);
    }
    let mut updated = doc::set_text(
        &source,
        "model.provider",
        &Value::String("auto".to_owned()),
        false,
    )
    .context("reset model.provider")?;
    if doc::get_path(&config, "model.base_url")
        .ok()
        .flatten()
        .is_some()
    {
        updated = doc::set_text(
            &updated,
            "model.base_url",
            &Value::String("https://openrouter.ai/api/v1".to_owned()),
            false,
        )
        .context("reset model.base_url")?;
    }
    crate::config_cmd::write_config(root, &updated)?;
    Ok(true)
}

/// Resolve a pool target to a zero-based position: exact id, then a 1-based digit index,
/// then a unique case-insensitive exact label.
fn resolve_target(pool: &[Value], target: &str) -> Result<usize> {
    let raw = target.trim();
    if raw.is_empty() {
        bail!("no credential target provided");
    }
    if let Some(index) = pool
        .iter()
        .position(|entry| entry.get("id").and_then(Value::as_str) == Some(raw))
    {
        return Ok(index);
    }
    let labels = pool
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            entry
                .get("label")
                .and_then(Value::as_str)
                .is_some_and(|label| label.trim().eq_ignore_ascii_case(raw))
        })
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    if raw.chars().all(|character| character.is_ascii_digit())
        && let Ok(position) = raw.parse::<usize>()
    {
        if (1..=pool.len()).contains(&position) {
            return Ok(position - 1);
        }
        if labels.len() == 1 {
            bail!(
                "no credential #{position}. A credential is labelled \"{raw}\"; a digit target always means the numbered position, so address it by entry id"
            );
        }
        bail!("no credential #{position}");
    }
    match labels.as_slice() {
        [index] => Ok(*index),
        [] => bail!("no credential matching '{raw}'"),
        _ => bail!("credential label '{raw}' is ambiguous; use the numeric index or entry id"),
    }
}

fn status_is_stale(entry: &Value) -> bool {
    const FIELDS: [&str; 8] = [
        "last_status",
        "last_status_at",
        "last_error_code",
        "last_error_reason",
        "last_error_message",
        "last_error_reset_at",
        "model_cooldowns",
        "model_cooldown_kinds",
    ];
    FIELDS.iter().any(|field| {
        entry.get(*field).is_some_and(|value| {
            !value.is_null()
                && !(value.as_str().is_some_and(|text| text.trim().is_empty()))
                && !(value.as_array().is_some_and(Vec::is_empty))
                && !(value.as_object().is_some_and(serde_json::Map::is_empty))
        })
    }) || entry
        .get("extra")
        .and_then(Value::as_object)
        .is_some_and(|extra| extra.contains_key("failure_reason"))
}

fn clear_status(entry: &mut Value) -> bool {
    if !status_is_stale(entry) {
        return false;
    }
    if let Some(object) = entry.as_object_mut() {
        for field in [
            "last_status",
            "last_status_at",
            "last_error_code",
            "last_error_reason",
            "last_error_message",
            "last_error_reset_at",
            "model_cooldowns",
            "model_cooldown_kinds",
        ] {
            object.insert(field.to_owned(), Value::Null);
        }
        object.insert(
            "status_cleared_at".to_owned(),
            Value::from(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0.0, |elapsed| elapsed.as_secs_f64()),
            ),
        );
        if let Some(extra) = object.get_mut("extra").and_then(Value::as_object_mut) {
            extra.remove("failure_reason");
        }
    }
    true
}

/// Clear exhaustion/error status for every pooled credential or one target.
pub fn reset(root: &Path, provider: &str, target: Option<&str>) -> Result<()> {
    let mut store = mutable_store(root)?;
    let message = {
        let pool = store
            .get_mut("credential_pool")
            .and_then(Value::as_object_mut)
            .and_then(|pool| pool.get_mut(provider))
            .and_then(Value::as_array_mut)
            .ok_or_else(|| anyhow::anyhow!("no credential pool for '{provider}'"))?;
        match target.map(str::trim).filter(|target| !target.is_empty()) {
            None => {
                let mut count = 0;
                for entry in pool.iter_mut() {
                    if clear_status(entry) {
                        count += 1;
                    }
                }
                format!("Reset status on {count} {provider} credentials")
            }
            Some(target) => {
                let index = resolve_target(pool, target)?;
                let label = label(&pool[index], "label").unwrap_or_else(|| "credential".to_owned());
                clear_status(&mut pool[index]);
                format!(
                    "Reset status on {provider} credential #{} ({label})",
                    index + 1
                )
            }
        }
    };
    save(root, &store)?;
    println!("{message}");
    Ok(())
}

/// Move one pooled credential to a priority position and renumber the pool contiguously.
pub fn priority(root: &Path, provider: &str, target: &str, requested: i64) -> Result<()> {
    let mut store = mutable_store(root)?;
    let (message, note) = {
        let pool = store
            .get_mut("credential_pool")
            .and_then(Value::as_object_mut)
            .and_then(|pool| pool.get_mut(provider))
            .and_then(Value::as_array_mut)
            .ok_or_else(|| anyhow::anyhow!("no credential pool for '{provider}'"))?;
        if pool.is_empty() {
            bail!("no {provider} credentials in the pool");
        }
        let index = resolve_target(pool, target)?;
        let entry = pool.remove(index);
        let label = label(&entry, "label").unwrap_or_else(|| "credential".to_owned());
        let position = requested.clamp(0, pool.len() as i64) as usize;
        pool.insert(position, entry);
        for (priority, entry) in pool.iter_mut().enumerate() {
            if let Some(object) = entry.as_object_mut() {
                object.insert("priority".to_owned(), Value::from(priority));
            }
        }
        let message = format!(
            "Set {provider} credential \"{label}\" to priority {position} (#{} in `hermes auth list {provider}`)",
            position + 1
        );
        let note = (requested != position as i64).then(|| {
            format!(
                "note: requested priority {requested}; effective priority is {position} because the pool has {} credentials, so it was clamped",
                pool.len()
            )
        });
        (message, note)
    };
    save(root, &store)?;
    println!("{message}");
    if let Some(note) = note {
        eprintln!("{note}");
    }
    Ok(())
}

fn provider_state<'a>(store: &'a Value, provider: &str) -> Option<&'a Value> {
    store
        .get("providers")
        .and_then(Value::as_object)
        .and_then(|providers| providers.get(provider))
}

fn pool_entries<'a>(store: &'a Value, provider: &str) -> Vec<&'a Value> {
    store
        .get("credential_pool")
        .and_then(Value::as_object)
        .and_then(|pool| pool.get(provider))
        .and_then(Value::as_array)
        .map(|entries| entries.iter().collect())
        .unwrap_or_default()
}

fn label(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// List provider state and credential-pool labels, optionally for one provider.
pub fn list(root: &Path, provider_filter: Option<&str>) -> Result<()> {
    let Some(store) = store(root)? else {
        println!("No stored credentials.");
        return Ok(());
    };
    let mut providers = store
        .get("providers")
        .and_then(Value::as_object)
        .map(|providers| providers.keys().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    if let Some(pool) = store.get("credential_pool").and_then(Value::as_object) {
        for provider in pool.keys() {
            if !providers.contains(provider) {
                providers.push(provider.clone());
            }
        }
    }
    providers.sort();
    if providers.is_empty() {
        println!("No provider credentials stored.");
        return Ok(());
    }
    for provider in &providers {
        if provider_filter.is_some_and(|filter| filter != provider) {
            continue;
        }
        let state = provider_state(&store, provider).unwrap_or(&Value::Null);
        let pool = pool_entries(&store, provider);
        let logged_in = state
            .get("logged_in")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let kind = label(state, "type")
            .or_else(|| label(state, "auth_type"))
            .or_else(|| pool.first().and_then(|entry| label(entry, "auth_type")))
            .unwrap_or_else(|| "api-key".to_owned());
        let account = label(state, "account")
            .or_else(|| label(state, "email"))
            .or_else(|| label(state, "label"))
            .or_else(|| pool.first().and_then(|entry| label(entry, "label")));
        let mut line = format!(
            "  {provider}  {}  {kind}",
            if logged_in {
                "✓ logged in"
            } else {
                "— stored"
            }
        );
        if let Some(account) = account {
            line.push_str(&format!("  ({account})"));
        }
        if !pool.is_empty() {
            line.push_str(&format!("  pool={}", pool.len()));
            let exhausted = pool
                .iter()
                .filter(|entry| label(entry, "last_status").as_deref() == Some("exhausted"))
                .count();
            if exhausted > 0 {
                line.push_str(&format!("  exhausted={exhausted}"));
            }
        }
        println!("{line}");
        let cooling = pool.iter().any(|entry| {
            entry
                .get("model_cooldowns")
                .and_then(Value::as_object)
                .is_some_and(|cooldowns| !cooldowns.is_empty())
        });
        if cooling {
            println!(
                "  Model cooldowns expire on their own; `hermes auth reset {provider}` clears them now."
            );
        }
    }
    Ok(())
}

/// Show one provider's stored state and pool labels.
pub fn status(root: &Path, provider: &str) -> Result<()> {
    let Some(store) = store(root)? else {
        bail!("no stored credentials for '{provider}'");
    };
    let state = provider_state(&store, provider);
    let pool = pool_entries(&store, provider);
    if state.is_none() && pool.is_empty() {
        bail!("no stored credentials for '{provider}'");
    }
    let logged_in = state
        .as_ref()
        .and_then(|state| state.get("logged_in"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    println!(
        "{provider}: {}",
        if logged_in {
            "logged in"
        } else {
            "stored credential"
        }
    );
    if let Some(state) = state {
        for key in [
            "type",
            "auth_type",
            "account",
            "email",
            "label",
            "active_provider",
        ] {
            if let Some(value) = label(state, key) {
                println!("  {key}: {value}");
            }
        }
    }
    if pool.is_empty() {
        println!("  pool: empty");
    } else {
        println!("  pool: {} credential(s)", pool.len());
        for (index, entry) in pool.iter().enumerate() {
            let entry_label = label(entry, "label").unwrap_or_else(|| format!("#{index}"));
            let priority = entry.get("priority").and_then(Value::as_i64);
            let kind = label(entry, "type")
                .or_else(|| label(entry, "auth_type"))
                .unwrap_or_else(|| "api-key".to_owned());
            let status = label(entry, "last_status");
            let error = label(entry, "last_error_message")
                .or_else(|| label(entry, "last_error_reason"))
                .or_else(|| label(entry, "last_error_code"));
            let cooldowns = entry
                .get("model_cooldowns")
                .and_then(Value::as_object)
                .map_or(0, serde_json::Map::len);
            let mut line = format!("    {entry_label}  {kind}");
            if let Some(priority) = priority {
                line.push_str(&format!("  priority={priority}"));
            }
            if let Some(status) = status {
                line.push_str(&format!("  status={status}"));
            }
            if let Some(error) = error {
                line.push_str(&format!("  ({error})"));
            }
            println!("{line}");
            if cooldowns > 0 {
                println!("      cooling down for {cooldowns} model(s)");
            }
        }
    }
    Ok(())
}

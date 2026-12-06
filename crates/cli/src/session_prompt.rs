//! Per-session system prompt, assembled once and reused on resume.
//!
//! Upstream persists the assembled prompt in `sessions.system_prompt` and reuses it
//! verbatim on every later turn so the provider's prompt cache keeps matching. It
//! rebuilds only when the stored text is missing or empty, or when its runtime identity
//! (model, provider, working directory) no longer matches. The Rust prompt carries no
//! identity lines, so only the first condition applies here; an imported Python prompt is
//! reused as stored. Request-level system text is never part of the stored prompt.
use std::path::Path;

use anyhow::{Context, Result};
use hermes_contracts::SessionId;

use crate::tools::Tools;

/// Return the session's system prompt: the stored one when present, otherwise assemble
/// it from the persona, memory guidance and memory blocks, persist it, and return it.
/// Rows written before whole prompts were persisted pinned only the memory blocks; those
/// blocks still seed the rebuilt prompt so the session keeps the memory it started with.
pub async fn resolve(
    root: &Path,
    id: &SessionId,
    tools: &mut Tools,
    soul: Option<String>,
) -> Result<Option<String>> {
    if let Some(stored) = hermes_sqlite::stored_system_prompt(root.to_path_buf(), id.clone())
        .await
        .map_err(anyhow::Error::from_boxed)
        .context("read stored session system prompt")?
    {
        return Ok(Some(stored));
    }
    if let Some(legacy) = hermes_sqlite::legacy_memory_snapshot(root.to_path_buf(), id.clone())
        .await
        .map_err(anyhow::Error::from_boxed)
        .context("read legacy session memory snapshot")?
    {
        tools.pin_memory_snapshot(legacy);
    }
    let Some(fresh) = tools
        .system_prompt(soul)
        .filter(|prompt| !prompt.is_empty())
    else {
        return Ok(None);
    };
    hermes_sqlite::pin_system_prompt(root.to_path_buf(), id.clone(), fresh)
        .await
        .map(Some)
        .map_err(anyhow::Error::from_boxed)
        .context("persist session system prompt")
}

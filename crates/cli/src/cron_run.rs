//! Explicit prompt-only execution. JSON is read-only; SQLite fences Rust runs.
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Duration as ChronoDuration, Timelike, Utc};
use chrono_tz::Tz;
use clap::ValueEnum;
use hermes_config::model::ModelConfig;
use hermes_contracts::SessionId;
use hermes_runtime::cron_expression::CronExpression;
use hermes_runtime::{Session, TurnInput, TurnLimits, run_turn};
use hermes_sqlite::{CronOutcome, SqliteCronClaims, SqliteSession};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::{ApiMode, ChatModel, FixtureModel, Tools, cron_list, logs_cmd, profiles};

#[derive(Clone, Copy, ValueEnum)]
pub enum Resolution {
    Succeeded,
    Failed,
}

struct Job {
    prompt: String,
    occurrence: String,
}

fn lookup(root: &std::path::Path, id: &str) -> Result<Value> {
    let jobs = cron_list::read_jobs(root)?;
    let mut matches = jobs.into_iter().filter(|j| {
        j.get("id").and_then(Value::as_str) == Some(id)
            || j.get("name").and_then(Value::as_str) == Some(id)
    });
    let value = matches.next().context("job not found")?;
    ensure!(matches.next().is_none(), "duplicate job ID");
    Ok(value)
}

fn occurrence(value: &Value) -> Result<String> {
    let next = value
        .get("last_run_at")
        .and_then(Value::as_str)
        .or_else(|| value.get("next_run_at").and_then(Value::as_str))
        .context(
            "job requires next_run_at or last_run_at; supply --occurrence for historical status",
        )?;
    Ok(DateTime::parse_from_rfc3339(next)
        .context("next_run_at must include an offset")?
        .with_timezone(&Utc)
        .to_rfc3339())
}

fn job(root: &std::path::Path, id: &str, profile_timezone: Option<&str>) -> Result<Job> {
    let value = lookup(root, id)?;
    let object = value.as_object().context("invalid job")?;
    // Refuse unknown fields instead of silently dropping execution instructions.
    const ALLOWED: &[&str] = &[
        "id",
        "name",
        "prompt",
        "enabled",
        "state",
        "paused_at",
        "schedule",
        "schedule_display",
        "next_run_at",
        "last_run_at",
        "created_at",
        "updated_at",
        "catch_up",
        "grace_minutes",
        "paused_reason",
        "last_error",
        "last_failure",
        "last_dispatch",
        "skills",
        "no_agent",
        "repeat",
        "failure_streak",
        "last_status",
        "last_run_silent",
        "deliver",
        "timezone",
    ];
    for (key, value) in object {
        ensure!(
            ALLOWED.contains(&key.as_str()) || value.is_null(),
            "unsupported job field: {key}"
        );
    }
    ensure!(
        object
            .get("skills")
            .is_none_or(|v| v.is_null() || v.as_array().is_some_and(Vec::is_empty)),
        "unsupported job field: skills"
    );
    ensure!(
        object
            .get("no_agent")
            .is_none_or(|v| v.is_null() || v == false),
        "unsupported job field: no_agent"
    );
    ensure!(
        object
            .get("failure_streak")
            .is_none_or(|v| v.is_null() || v.is_u64()),
        "invalid failure_streak"
    );
    ensure!(
        object
            .get("deliver")
            .is_none_or(|v| v.is_null() || v.as_str() == Some("local")),
        "unsupported job field: deliver"
    );
    ensure!(
        object
            .get("last_status")
            .is_none_or(|v| v.is_null() || matches!(v.as_str(), Some("ok" | "error" | "missed"))),
        "unsupported job field: last_status"
    );
    ensure!(
        object
            .get("last_run_silent")
            .is_none_or(|v| v.is_null() || v == false),
        "unsupported job field: last_run_silent"
    );
    ensure!(
        object.get("state").and_then(Value::as_str) != Some("completed"),
        "job is completed (retired one-shot or exhausted repeat); it has no occurrence to run"
    );
    ensure!(
        match object.get("state") {
            None | Some(Value::Null) => true,
            Some(Value::String(state)) => matches!(state.as_str(), "scheduled" | "paused"),
            Some(_) => false,
        },
        "job state must be scheduled or paused"
    );
    ensure!(
        match object.get("enabled") {
            None | Some(Value::Null) => true,
            Some(Value::Bool(_)) => true,
            Some(_) => false,
        },
        "job has invalid enabled state"
    );
    let prompt = object
        .get("prompt")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .context("job requires a prompt")?
        .to_owned();
    let schedule = object
        .get("schedule")
        .and_then(Value::as_object)
        .context("job requires a schedule")?;
    let kind = schedule
        .get("kind")
        .and_then(Value::as_str)
        .context("schedule requires kind")?;
    let next = object.get("next_run_at").and_then(Value::as_str);
    let instant = match next {
        Some(next) => DateTime::parse_from_rfc3339(next)
            .context("next_run_at must include an offset")?
            .with_timezone(&Utc),
        None => Utc::now(),
    };
    ensure!(
        kind == "cron" || object.get("timezone").is_none_or(Value::is_null),
        "job timezone is only supported for cron schedules"
    );
    match kind {
        "once" => ensure!(
            schedule
                .keys()
                .all(|k| matches!(k.as_str(), "kind" | "run_at" | "display")),
            "unsupported one-shot schedule field"
        ),
        "interval" => {
            ensure!(
                schedule
                    .keys()
                    .all(|k| matches!(k.as_str(), "kind" | "minutes" | "display")),
                "unsupported interval schedule field"
            );
            ensure!(
                schedule
                    .get("minutes")
                    .and_then(Value::as_i64)
                    .is_some_and(|n| n > 0),
                "interval minutes must be positive"
            );
        }
        "cron" => {
            ensure!(
                schedule
                    .keys()
                    .all(|k| matches!(k.as_str(), "kind" | "expr" | "display")),
                "unsupported cron schedule field"
            );
            let expression = schedule
                .get("expr")
                .and_then(Value::as_str)
                .context("cron schedule requires expr")?;
            let expression = CronExpression::parse(expression)
                .context("unsupported or invalid numeric cron expression")?;
            let job_timezone = match object.get("timezone") {
                None | Some(Value::Null) => None,
                Some(Value::String(zone)) if zone.trim().is_empty() => None,
                Some(Value::String(zone)) => Some(zone.as_str()),
                _ => bail!("invalid job timezone"),
            };
            let zone_name = job_timezone
                .or(profile_timezone)
                .context("cron occurrence verification requires an explicit IANA timezone")?;
            let zone: Tz = zone_name
                .parse()
                .context("cron timezone must be a valid IANA timezone")?;
            if next.is_some() {
                ensure!(
                    instant.second() == 0 && instant.nanosecond() == 0,
                    "cron occurrence must be minute-aligned"
                );
                let base = instant
                    .checked_sub_signed(ChronoDuration::minutes(1))
                    .context("cron occurrence is out of range")?;
                let expected = expression
                    .next_after(base.into(), zone)
                    .context("cannot verify cron occurrence")?;
                ensure!(
                    expected.with_timezone(&Utc) == instant,
                    "stored next_run_at does not match the cron expression and timezone"
                );
            }
        }
        _ => bail!("only one-shot, interval, and supported numeric cron jobs are supported"),
    }
    if let Some(repeat) = object.get("repeat").filter(|v| !v.is_null()) {
        let repeat = repeat.as_object().context("invalid repeat")?;
        let completed = repeat
            .get("completed")
            .and_then(Value::as_u64)
            .context("invalid repeat state")?;
        ensure!(
            repeat.len() == 2 && (kind == "interval" || kind == "cron" || completed == 0),
            "unsupported repeat state"
        );
        let times = repeat.get("times").context("invalid repeat times")?;
        ensure!(
            times.is_null() || times.as_u64().is_some_and(|t| t > 0),
            "unsupported repeat limit"
        );
        if let Some(times) = times.as_u64() {
            ensure!(completed < times, "repeat limit already reached");
        }
    }
    if let Some(display) = schedule.get("display") {
        ensure!(display.is_string(), "invalid schedule display");
    }
    if kind == "once" {
        let run_at = schedule
            .get("run_at")
            .and_then(Value::as_str)
            .context("one-shot requires run_at")?;
        if next.is_some() {
            ensure!(
                DateTime::parse_from_rfc3339(run_at)
                    .context("run_at must include an offset")?
                    .with_timezone(&Utc)
                    == instant,
                "one-shot run_at and next_run_at differ"
            );
        }
    }
    Ok(Job {
        prompt,
        occurrence: instant.to_rfc3339(),
    })
}

pub(crate) fn adapter(error: hermes_runtime::AdapterError) -> anyhow::Error {
    anyhow::Error::from_boxed(error)
}

pub(crate) fn build_model(
    root: &std::path::Path,
    config: &ModelConfig,
    tools: &Tools,
    fixture: Option<&std::path::Path>,
) -> Result<ChatModel> {
    if let Some(path) = fixture {
        return Ok(ChatModel::Fixture(FixtureModel::open(path)?));
    }
    let custom = crate::providers::main_route(config, None, None);
    let base_url = custom
        .as_ref()
        .map(|route| route.base_url.as_str())
        .or(config.base_url.as_deref())
        .context("set model.base_url in profile")?;
    let model = config
        .model
        .clone()
        .or_else(|| custom.as_ref().and_then(|route| route.model.clone()))
        .context("set model.default in profile")?;
    let reasoning = config.reasoning_for_model(&model);
    let mode = match &custom {
        Some(route) => route.mode,
        None => ApiMode::resolve(None, config.api_mode.as_deref(), base_url)?,
    };
    let definitions = tools.definitions()?;
    let system = tools.system_prompt(profiles::read_soul(root)?);
    let main_model_name = model.clone();
    let built = crate::providers::build(crate::providers::Build {
        base_url,
        model,
        mode,
        stream: false,
        definitions,
        system_prompt: system,
        cache_ttl: config.cache_ttl,
        route_ttl_ceilings: &config.route_ttl_ceilings,
        reasoning,
    })?;
    let built = match &custom {
        Some(route) => crate::providers::finish(built, route)?,
        None => built,
    };
    Ok(crate::auxiliary::apply(
        built,
        &main_model_name,
        &config.compression,
        &config.custom_providers,
    ))
}

/// Run one prompt turn under an already-held claim. The outer error means the turn never
/// dispatched (claim released) or the claim was lost; the inner result is the turn outcome,
/// already recorded on the claim.
/// Prepend the job's durable notepad to its prompt, or leave the prompt byte-identical when empty.
fn notepad_prompt(root: &Path, job_id: &str, prompt: String) -> String {
    let Ok(notepad) = hermes_sqlite::CronNotepad::open(root) else {
        return prompt;
    };
    let Ok(notes) = notepad.list(job_id) else {
        return prompt;
    };
    if notes.is_empty() {
        return prompt;
    }
    let mut section = format!(
        "## Job notepad (persistent across runs)\nThis durable scratchpad survives between scheduled runs of this job. Update it via the CLI, e.g.:\n`hermes cron notepad {job_id} set <key> <value>` (also: get/delete/list; `hermes cron notepad {job_id} delete <key>` removes an entry).\n\n"
    );
    for note in notes {
        section.push_str(&format!("- {}: {}\n", note.key, note.value));
    }
    section.push('\n');
    format!("{section}{prompt}")
}

pub(crate) async fn execute_claimed(
    root: PathBuf,
    claims: &SqliteCronClaims,
    claim: &hermes_sqlite::CronClaim,
    model: &mut ChatModel,
    tools: &Tools,
    config: &ModelConfig,
    prompt: String,
) -> Result<Result<String>> {
    // Token-based session ID lets an operator find the transcript after interruption.
    let _ = logs_cmd::append(&root, "INFO", "cron", &claim.job_id, "run started");
    let session_id: SessionId = format!("cron-{}", claim.token).parse()?;
    eprintln!(
        "Cron claim {} occurrence {}; session {}",
        claim.token, claim.occurrence, session_id
    );
    let mut session = match SqliteSession::open(root.clone(), session_id, false).await {
        Ok(session) => session,
        Err(error) => {
            let reason = adapter(error);
            return match claims.release(claim).await {
                Ok(true) => Err(reason.context("session setup failed before dispatch; claim released")),
                Ok(false) => Err(reason.context(format!("session setup failed before dispatch; claim changed, inspect token {}", claim.token))),
                Err(release_error) => Err(reason.context(format!("session setup failed before dispatch; claim release failed ({release_error}), inspect token {}", claim.token))),
            };
        }
    };
    // Persist the prompt this run sends, as upstream does for every session it builds one for.
    if let Some(prompt) = model.system_prompt() {
        hermes_sqlite::pin_system_prompt(root.clone(), session.id().clone(), prompt.to_owned())
            .await
            .map_err(adapter)?;
    }
    let (tx, mut rx) = mpsc::channel(32);
    let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let result = run_turn(
        &mut session,
        model,
        tools,
        TurnInput::New(prompt),
        tx,
        CancellationToken::new(),
        TurnLimits {
            max_model_calls: config.max_turns.unwrap_or(32),
            timeout: Duration::from_secs(60),
            compaction: None,
        },
    )
    .await;
    drain.await?;
    let outcome = if result.is_ok() {
        CronOutcome::Succeeded
    } else {
        CronOutcome::Failed
    };
    ensure!(
        claims.finish(claim, outcome).await.map_err(adapter)?,
        "claim lost before completion; inspect session and claim"
    );
    let _ = logs_cmd::append(
        &root,
        if outcome == CronOutcome::Succeeded {
            "INFO"
        } else {
            "ERROR"
        },
        "cron",
        &claim.job_id,
        if outcome == CronOutcome::Succeeded {
            "run committed"
        } else {
            "run failed"
        },
    );
    Ok(result
        .map(|completed| completed.response)
        .map_err(anyhow::Error::from))
}

fn advance_after_run(
    root: &Path,
    id: &str,
    occurrence: &str,
    succeeded: bool,
    profile_timezone: Option<&str>,
) -> Result<()> {
    let path = root.join("cron/jobs.json");
    let raw = fs::read(&path).context("read cron jobs file")?;
    let mut doc: Value = serde_json::from_slice(&raw)?;
    let jobs = match &mut doc {
        Value::Array(jobs) => jobs,
        Value::Object(map) => map
            .get_mut("jobs")
            .and_then(Value::as_array_mut)
            .context("cron jobs field must be an array")?,
        _ => bail!("cron jobs file must contain an object or array"),
    };
    let job = jobs
        .iter_mut()
        .filter_map(Value::as_object_mut)
        .find(|job| {
            job.get("id").and_then(Value::as_str) == Some(id)
                || job.get("name").and_then(Value::as_str) == Some(id)
        })
        .context("job disappeared after run")?;
    let now = Utc::now();
    job.insert(
        "last_run_at".to_owned(),
        Value::String(occurrence.to_owned()),
    );
    job.insert(
        "last_status".to_owned(),
        Value::String(if succeeded { "ok" } else { "error" }.to_owned()),
    );
    let mut next = None;
    let schedule = job
        .get("schedule")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let kind = schedule
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    match kind.as_str() {
        "once" => {
            if succeeded {
                job.insert("state".to_owned(), Value::String("completed".to_owned()));
                job.insert("next_run_at".to_owned(), Value::Null);
            } else {
                job.insert(
                    "next_run_at".to_owned(),
                    Value::String(occurrence.to_owned()),
                );
            }
        }
        "interval" => {
            let minutes = schedule
                .get("minutes")
                .and_then(Value::as_i64)
                .unwrap_or_default();
            next = Some((now + ChronoDuration::minutes(minutes)).to_rfc3339());
        }
        "cron" => {
            let expression = schedule
                .get("expr")
                .and_then(Value::as_str)
                .context("cron job has no expression")?;
            let cron = CronExpression::parse(expression)
                .with_context(|| format!("invalid cron expression '{expression}'"))?;
            let zone = job
                .get("timezone")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|zone| !zone.is_empty())
                .map(str::parse::<Tz>)
                .transpose()
                .context("job timezone must be a valid IANA timezone")?
                .or_else(|| profile_timezone.and_then(|zone| zone.parse::<Tz>().ok()))
                .unwrap_or(Tz::UTC);
            next = cron
                .next_after(now.with_timezone(&zone).fixed_offset(), zone)
                .ok()
                .map(|at| at.to_rfc3339());
        }
        _ => {}
    }
    if let Some(mut repeat) = job.get("repeat").cloned().filter(Value::is_object) {
        let completed =
            repeat.get("completed").and_then(Value::as_u64).unwrap_or(0) + u64::from(succeeded);
        repeat["completed"] = json!(completed);
        if let Some(times) = repeat.get("times").and_then(Value::as_u64)
            && completed >= times
        {
            job.insert("state".to_owned(), Value::String("completed".to_owned()));
            next = None;
        }
        job.insert("repeat".to_owned(), repeat);
    }
    if kind != "once" {
        job.insert(
            "next_run_at".to_owned(),
            next.map_or(Value::Null, Value::String),
        );
    }
    if let Value::Object(map) = &mut doc {
        map.insert("updated_at".to_owned(), Value::String(now.to_rfc3339()));
    }
    crate::cron_list::write_jobs(root, &doc)
}

pub async fn run(root: PathBuf, id: &str, fixture: Option<PathBuf>) -> Result<()> {
    let config = ModelConfig::parse(&profiles::read_config(&root)?)
        .context("read profile model settings")?;
    let job = job(&root, id, config.timezone.as_deref())?;
    let tools = Tools::new(false, &[], None, &root).in_cron();
    let mut model = build_model(&root, &config, &tools, fixture.as_deref())?;
    let claims = SqliteCronClaims::open(root.clone())
        .await
        .map_err(adapter)?;
    let claim = claims
        .try_claim(id, &job.occurrence)
        .await
        .map_err(adapter)?
        .context("occurrence already finished or job has an outstanding claim")?;
    let prompt = notepad_prompt(&root, id, job.prompt);
    let outcome = execute_claimed(
        root.clone(),
        &claims,
        &claim,
        &mut model,
        &tools,
        &config,
        prompt,
    )
    .await;
    let succeeded = outcome.as_ref().is_ok_and(|inner| inner.is_ok());
    advance_after_run(
        &root,
        id,
        &job.occurrence,
        succeeded,
        config.timezone.as_deref(),
    )?;
    let response = outcome??;
    println!("{response}");
    Ok(())
}

pub async fn status(root: PathBuf, id: &str, explicit: Option<&str>) -> Result<()> {
    let occurrence = match explicit {
        Some(value) => DateTime::parse_from_rfc3339(value)
            .context("occurrence must include an offset")?
            .with_timezone(&Utc)
            .to_rfc3339(),
        None => occurrence(&lookup(&root, id)?)?,
    };
    let store = SqliteCronClaims::open(root).await.map_err(adapter)?;
    let outcome = store.outcome(id, &occurrence).await.map_err(adapter)?;
    println!(
        "occurrence: {}\noutcome: {}",
        occurrence,
        match outcome {
            Some(CronOutcome::Succeeded) => "succeeded",
            Some(CronOutcome::Failed) => "failed",
            Some(CronOutcome::Cancelled) => "cancelled",
            None => "not finished",
        }
    );
    Ok(())
}

pub async fn claim(root: PathBuf, id: &str) -> Result<()> {
    let store = SqliteCronClaims::open(root).await.map_err(adapter)?;
    if let Some(claim) = store.get(id).await.map_err(adapter)? {
        println!(
            "job: {}\noccurrence: {}\ntoken: {}\nsession: cron-{}",
            claim.job_id, claim.occurrence, claim.token, claim.token
        );
    } else {
        println!("No outstanding claim");
    }
    Ok(())
}

pub async fn resolve(root: PathBuf, id: &str, token: &str, resolution: Resolution) -> Result<()> {
    let store = SqliteCronClaims::open(root).await.map_err(adapter)?;
    let claim = store
        .get(id)
        .await
        .map_err(adapter)?
        .context("no outstanding claim")?;
    ensure!(claim.token == token, "claim token does not match");
    let outcome = match resolution {
        Resolution::Succeeded => CronOutcome::Succeeded,
        Resolution::Failed => CronOutcome::Failed,
    };
    ensure!(
        store.finish(&claim, outcome).await.map_err(adapter)?,
        "claim changed before resolution"
    );
    println!("Claim resolved");
    Ok(())
}

#[cfg(test)]
mod notepad_tests {
    use super::*;

    #[test]
    fn prepends_non_empty_notepads_and_leaves_empty_ones_alone() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(notepad_prompt(root, "job", "hello".to_owned()), "hello");
        let notepad = hermes_sqlite::CronNotepad::open(root).unwrap();
        notepad.set("job", "cursor", "42").unwrap();
        notepad.set("job", "state", "ready").unwrap();
        let prompt = notepad_prompt(root, "job", "hello".to_owned());
        assert!(prompt.starts_with("## Job notepad (persistent across runs)"));
        assert!(prompt.contains("- cursor: 42"));
        assert!(prompt.contains("- state: ready"));
        assert!(prompt.ends_with("hello"));
        assert_eq!(notepad_prompt(root, "other", "hello".to_owned()), "hello");
    }
}

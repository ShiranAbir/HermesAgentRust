//! `hermes cron remove|enable|disable` — edit the profile's `cron/jobs.json`.
//!
//! Ports the non-scheduling edit slice of upstream `hermes cron`: find a job by exact id or
//! unique prefix, remove it or flip its enabled flag, and rewrite the store atomically while
//! preserving the array/`{"jobs": [...]}` shape. Schedule creation/editing, pause/resume and
//! delivery remain gaps.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail, ensure};
use chrono::{
    DateTime, Duration, FixedOffset, LocalResult, NaiveDate, NaiveDateTime, TimeZone, Utc,
};
use chrono_tz::Tz;
use hermes_config::model::ModelConfig;
use hermes_runtime::cron_expression::CronExpression;
use hermes_runtime::cron_planning::next_interval;
use serde_json::{Value, json};
use uuid::Uuid;

fn jobs_path(root: &Path) -> PathBuf {
    root.join("cron").join("jobs.json")
}

fn load(root: &Path) -> Result<Value> {
    let path = jobs_path(root);
    let metadata = fs::symlink_metadata(&path)
        .with_context(|| format!("no cron jobs store at {}", path.display()))?;
    if !metadata.file_type().is_file() {
        bail!("cron jobs file must be a regular file");
    }
    serde_json::from_slice(&fs::read(&path).context("read cron jobs file")?)
        .context("parse cron jobs file")
}

fn jobs_mut(store: &mut Value) -> Result<&mut Vec<Value>> {
    match store {
        Value::Array(jobs) => Ok(jobs),
        Value::Object(root) => match root.get_mut("jobs") {
            Some(Value::Array(jobs)) => Ok(jobs),
            Some(_) => bail!("cron jobs field must be an array"),
            None => bail!("cron jobs file has no jobs array"),
        },
        _ => bail!("cron jobs file must contain an object or array"),
    }
}

fn job_id(job: &Value) -> Option<&str> {
    job.get("id").and_then(Value::as_str)
}

fn find_index(jobs: &[Value], target: &str) -> Result<usize> {
    if let Some(index) = jobs.iter().position(|job| job_id(job) == Some(target)) {
        return Ok(index);
    }
    if let Some(index) = jobs
        .iter()
        .position(|job| job.get("name").and_then(Value::as_str) == Some(target))
    {
        return Ok(index);
    }
    let matches = jobs
        .iter()
        .enumerate()
        .filter(|(_, job)| job_id(job).is_some_and(|id| id.starts_with(target)))
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [] => bail!("no cron job matching '{target}'"),
        [index] => Ok(*index),
        _ => bail!("cron job prefix '{target}' is ambiguous"),
    }
}

fn save(root: &Path, store: &Value) -> Result<()> {
    crate::cron_list::write_jobs(root, store).context("write cron jobs file")
}

/// Options accepted by `cron create`; unsupported upstream flags are rejected at the CLI.
pub struct CreateRequest {
    pub schedule: String,
    pub prompt: Option<String>,
    pub name: Option<String>,
    pub deliver: Option<String>,
    pub repeat: Option<i64>,
    pub paused: bool,
    pub paused_reason: Option<String>,
    pub timezone: Option<String>,
    pub grace_minutes: Option<i64>,
    pub catch_up: Option<bool>,
    pub wrap_response: Option<bool>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub base_url: Option<String>,
    pub pinned: bool,
    pub skills: Vec<String>,
    pub script: Option<String>,
    pub no_agent: bool,
    pub monitor_script: Option<String>,
    pub monitor_url: Option<String>,
    pub workdir: Option<String>,
    pub interpreter: Option<String>,
    pub continuity: bool,
    pub failure_deliver: Option<String>,
    pub reasoning_effort: Option<String>,
}

fn normalize_skills(skills: &[String]) -> Vec<String> {
    let mut normalized = Vec::new();
    for skill in skills {
        let skill = skill.trim();
        if !skill.is_empty() && !normalized.iter().any(|entry| entry == skill) {
            normalized.push(skill.to_owned());
        }
    }
    normalized
}

fn parse_duration(text: &str) -> Result<i64> {
    let text = text.trim().to_lowercase();
    let split = text
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(text.len());
    let (digits, unit) = text.split_at(split);
    let value: i64 = if digits.is_empty() {
        1
    } else {
        digits.parse().context("duration number is too large")?
    };
    let multiplier = match unit.trim() {
        "m" | "min" | "mins" | "minute" | "minutes" => 1,
        "h" | "hr" | "hrs" | "hour" | "hours" => 60,
        "d" | "day" | "days" => 1440,
        _ => bail!(
            "invalid duration '{text}'. Use a format like '30m', '2h', '1d' or a bare unit like 'hour'"
        ),
    };
    Ok(value * multiplier)
}

fn looks_like_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 10
        && bytes[0..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[7] == b'-'
        && bytes[8..10].iter().all(u8::is_ascii_digit)
}

fn parse_timestamp(text: &str, zone: Tz) -> Result<DateTime<FixedOffset>> {
    if let Ok(aware) = DateTime::parse_from_rfc3339(text) {
        return Ok(aware);
    }
    let naive = [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
    ]
    .iter()
    .find_map(|format| NaiveDateTime::parse_from_str(text, format).ok())
    .or_else(|| {
        NaiveDate::parse_from_str(text, "%Y-%m-%d")
            .ok()
            .and_then(|date| date.and_hms_opt(0, 0, 0))
    })
    .with_context(|| format!("invalid timestamp '{text}'"))?;
    match zone.from_local_datetime(&naive) {
        LocalResult::Single(local) => Ok(local.fixed_offset()),
        LocalResult::Ambiguous(early, _) => Ok(early.fixed_offset()),
        LocalResult::None => bail!("timestamp '{text}' falls in a daylight-saving gap"),
    }
}

fn parse_clock_time(text: &str) -> Option<(u8, u8)> {
    let text = text.trim().to_lowercase().replace(' ', "");
    if text.is_empty() {
        return None;
    }
    if matches!(text.as_str(), "noon" | "midday") {
        return Some((12, 0));
    }
    if text == "midnight" {
        return Some((0, 0));
    }
    let (body, meridiem) = if let Some(body) = text.strip_suffix("am") {
        (body, Some("am"))
    } else if let Some(body) = text.strip_suffix("pm") {
        (body, Some("pm"))
    } else {
        (text.as_str(), None)
    };
    let (hour_text, minute_text) = body.split_once(':').unwrap_or((body, "0"));
    let hour: u8 = hour_text.parse().ok()?;
    let minute: u8 = minute_text.parse().ok()?;
    let hour = match meridiem {
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some("pm") => hour % 12 + 12,
        Some(_) => hour % 12,
        None => hour,
    };
    (hour <= 23 && minute <= 59).then_some((hour, minute))
}

fn weekday_cron(name: &str) -> Option<&'static str> {
    match name {
        "sunday" | "sun" => Some("0"),
        "monday" | "mon" => Some("1"),
        "tuesday" | "tue" | "tues" => Some("2"),
        "wednesday" | "wed" | "weds" => Some("3"),
        "thursday" | "thu" | "thur" | "thurs" => Some("4"),
        "friday" | "fri" => Some("5"),
        "saturday" | "sat" => Some("6"),
        _ => None,
    }
}

fn day_spec_cron(name: &str) -> Option<&'static str> {
    match name {
        "day" | "daily" | "everyday" => Some("*"),
        "weekday" | "weekdays" => Some("1-5"),
        "weekend" | "weekends" => Some("0,6"),
        _ => None,
    }
}

fn natural_every_to_cron(rest: &str) -> Option<String> {
    let tokens = rest
        .to_lowercase()
        .replace(',', " ")
        .split_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if tokens.is_empty() {
        return None;
    }
    let mut dow = day_spec_cron(&tokens[0]).map(str::to_owned);
    let mut index = 1;
    if dow.is_none() {
        let mut days = Vec::new();
        index = tokens.len();
        for (position, token) in tokens.iter().enumerate() {
            if token == "and" {
                continue;
            }
            let Some(mapped) = weekday_cron(token) else {
                index = position;
                break;
            };
            if !days.iter().any(|day| day == mapped) {
                days.push(mapped.to_owned());
            }
        }
        if days.is_empty() {
            return None;
        }
        dow = Some(days.join(","));
    }
    let mut time_tokens = &tokens[index..];
    if time_tokens.first().is_some_and(|token| token == "at") {
        time_tokens = &time_tokens[1..];
    }
    if time_tokens.is_empty() {
        return None;
    }
    let (hour, minute) = parse_clock_time(&time_tokens.join(" "))?;
    Some(format!(
        "{minute} {hour} * * {}",
        dow.unwrap_or_else(|| "*".to_owned())
    ))
}

fn parse_schedule(
    schedule: &str,
    now: DateTime<FixedOffset>,
    zone: Tz,
) -> Result<(Value, String, Option<DateTime<FixedOffset>>)> {
    let original = schedule.trim();
    let lower = original.to_lowercase();
    let is_every = lower.starts_with("every ");
    let rest = if is_every {
        original[6..].trim()
    } else {
        lower.as_str()
    };
    if let Some(expression) = natural_every_to_cron(rest) {
        let cron = CronExpression::parse(&expression)
            .with_context(|| format!("invalid natural-language schedule '{original}'"))?;
        let next = cron
            .next_after(now, zone)
            .with_context(|| format!("cannot compute the next run for '{original}'"))?;
        return Ok((
            json!({"kind": "cron", "expr": expression, "display": original}),
            original.to_owned(),
            Some(next),
        ));
    }
    if is_every {
        let minutes = parse_duration(rest).map_err(|_| {
            anyhow!(
                "invalid schedule '{original}'. Use a duration ('every 2h'), a weekday phrase ('every monday 9am') or a cron expression"
            )
        })?;
        let next = next_interval(now, None, minutes).context("interval overflow")?;
        let display = format!("every {minutes}m");
        return Ok((
            json!({"kind": "interval", "minutes": minutes, "display": display}),
            display,
            Some(next),
        ));
    }

    let parts = original.split_whitespace().collect::<Vec<_>>();
    if parts.len() >= 5
        && parts.iter().take(5).all(|part| {
            part.chars().all(|character| {
                character.is_ascii_alphanumeric()
                    || matches!(character, '*' | '-' | ',' | '/' | '|')
            })
        })
    {
        if parts.len() > 5 {
            bail!("six-field cron expressions are not ported; use a five-field expression");
        }
        let expression = CronExpression::parse(original)
            .with_context(|| format!("invalid cron expression '{original}'"))?;
        let next = expression
            .next_after(now, zone)
            .with_context(|| format!("cannot compute the next run for '{original}'"))?;
        return Ok((
            json!({"kind": "cron", "expr": original, "display": original}),
            original.to_owned(),
            Some(next),
        ));
    }

    if original.contains('T') || looks_like_date(original) {
        let run_at = parse_timestamp(original, zone)?;
        let display = format!("once at {}", run_at.format("%Y-%m-%d %H:%M"));
        return Ok((
            json!({"kind": "once", "run_at": run_at.to_rfc3339(), "display": display}),
            display,
            Some(run_at),
        ));
    }

    if lower.starts_with("in ") {
        let duration = original[3..].trim();
        let minutes = parse_duration(duration)
            .with_context(|| format!("invalid duration '{duration}' after 'in '"))?;
        let run_at = now
            .checked_add_signed(Duration::minutes(minutes))
            .context("one-shot timestamp overflow")?;
        let display = format!("once in {duration}");
        return Ok((
            json!({"kind": "once", "run_at": run_at.to_rfc3339(), "display": display}),
            display,
            Some(run_at),
        ));
    }

    let minutes = parse_duration(original).map_err(|_| {
        anyhow!(
            "invalid schedule '{original}'. Use an interval ('30m', 'every 2h'), a one-shot ('in 30m' or an ISO timestamp) or a cron expression ('0 9 * * *')"
        )
    })?;
    let next = next_interval(now, None, minutes).context("interval overflow")?;
    let display = format!("every {minutes}m");
    Ok((
        json!({"kind": "interval", "minutes": minutes, "display": display}),
        display,
        Some(next),
    ))
}

fn load_for_create(root: &Path) -> Result<Value> {
    let cron = root.join("cron");
    fs::create_dir_all(&cron).context("create profile cron directory")?;
    let path = jobs_path(root);
    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            if !metadata.file_type().is_file() {
                bail!("cron jobs file must be a regular file");
            }
            serde_json::from_slice(&fs::read(&path).context("read cron jobs file")?)
                .context("parse cron jobs file")
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(json!({"jobs": []})),
        Err(error) => Err(error).context("inspect cron jobs file"),
    }
}

/// Options accepted by `cron edit`; unsupported upstream flags are rejected at the CLI.
pub struct EditRequest {
    pub job: String,
    pub schedule: Option<String>,
    pub prompt: Option<String>,
    pub name: Option<String>,
    pub deliver: Option<String>,
    pub repeat: Option<i64>,
    pub timezone: Option<String>,
    pub grace_minutes: Option<i64>,
    pub catch_up: Option<bool>,
    pub wrap_response: Option<bool>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub base_url: Option<String>,
    pub pinned: Option<bool>,
    pub skills: Option<Vec<String>>,
    pub add_skills: Vec<String>,
    pub remove_skills: Vec<String>,
    pub clear_skills: bool,
    pub script: Option<String>,
    pub no_agent: Option<bool>,
    pub monitor_script: Option<String>,
    pub monitor_url: Option<String>,
    pub workdir: Option<String>,
    pub interpreter: Option<String>,
    pub continuity: Option<bool>,
    pub failure_deliver: Option<String>,
    pub reasoning_effort: Option<String>,
}

/// Update a job's schedule, prompt, name, delivery or repeat budget.
fn request_has_field(request: &EditRequest, key: &str) -> bool {
    match key {
        "monitor_script" => request.monitor_script.is_some(),
        "monitor_url" => request.monitor_url.is_some(),
        "workdir" => request.workdir.is_some(),
        "interpreter" => request.interpreter.is_some(),
        _ => false,
    }
}

pub fn edit(root: &Path, request: EditRequest) -> Result<()> {
    ensure!(
        request.schedule.is_some()
            || request.prompt.is_some()
            || request.name.is_some()
            || request.deliver.is_some()
            || request.repeat.is_some()
            || request.timezone.is_some()
            || request.grace_minutes.is_some()
            || request.catch_up.is_some()
            || request.wrap_response.is_some()
            || request.model.is_some()
            || request.provider.is_some()
            || request.base_url.is_some()
            || request.pinned.is_some()
            || request.skills.is_some()
            || !request.add_skills.is_empty()
            || !request.remove_skills.is_empty()
            || request.clear_skills
            || request.script.is_some()
            || request.no_agent.is_some()
            || request.monitor_script.is_some()
            || request.monitor_url.is_some()
            || request.workdir.is_some()
            || request.interpreter.is_some()
            || request.continuity.is_some()
            || request.failure_deliver.is_some()
            || request.reasoning_effort.is_some(),
        "no changes requested; pass --schedule, --prompt, --name, --deliver, --repeat, --timezone, --grace-minutes, --catch-up, --wrap-response, --model, --provider, --base-url, --skill, --add-skill, --remove-skill, --clear-skills, --script, --no-agent, --monitor-script, --monitor-url, --workdir, --interpreter, --continuity, --failure-deliver or --reasoning-effort"
    );
    let config = ModelConfig::parse(&crate::profiles::read_config(root)?)
        .context("read profile model settings")?;
    let profile_zone = config
        .timezone
        .as_deref()
        .map(str::parse::<Tz>)
        .transpose()
        .context("profile timezone must be a valid IANA timezone")?
        .unwrap_or(Tz::UTC);

    let mut store = load(root)?;
    let jobs = jobs_mut(&mut store)?;
    let index = find_index(jobs, &request.job)?;
    let job = jobs[index]
        .as_object_mut()
        .context("cron job entry must be an object")?;
    let id = job
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or(&request.job)
        .to_owned();
    let terminal = matches!(
        job.get("state").and_then(Value::as_str),
        Some("completed" | "error")
    );
    ensure!(
        !terminal || request.schedule.is_none(),
        "cannot edit a finished cron job '{id}'; use cron resume --run-now or --at"
    );
    let paused = job.get("state").and_then(Value::as_str) == Some("paused");
    let pinned_zone = request
        .timezone
        .as_deref()
        .map(str::trim)
        .filter(|zone| !zone.is_empty())
        .map(str::parse::<Tz>)
        .transpose()
        .context("job timezone must be a valid IANA timezone")?;
    let job_zone = job
        .get("timezone")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|zone| !zone.is_empty())
        .map(str::parse::<Tz>)
        .transpose()
        .context("stored job timezone is not a valid IANA timezone")?;
    let zone = pinned_zone.or(job_zone).unwrap_or(profile_zone);
    let now = Utc::now().with_timezone(&zone).fixed_offset();

    if let Some(prompt) = request.prompt.as_deref() {
        let prompt = prompt.trim();
        ensure!(!prompt.is_empty(), "a prompt is required");
        job.insert("prompt".to_owned(), Value::String(prompt.to_owned()));
    }
    if let Some(name) = request.name.as_deref() {
        let name = name.trim();
        ensure!(!name.is_empty(), "a name is required");
        job.insert("name".to_owned(), Value::String(name.to_owned()));
    }
    if let Some(deliver) = request.deliver.as_deref() {
        let deliver = deliver.trim();
        ensure!(
            deliver == "local",
            "only local cron delivery is ported; '{deliver}' is not supported"
        );
        job.insert("deliver".to_owned(), Value::String(deliver.to_owned()));
    }
    let job_kind = if let Some(schedule) = request.schedule.as_deref() {
        parse_schedule(schedule, now, zone)?.0["kind"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    } else {
        job.get("schedule")
            .and_then(|schedule| schedule.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    if let Some(timezone) = request
        .timezone
        .as_deref()
        .map(str::trim)
        .filter(|zone| !zone.is_empty())
    {
        ensure!(
            job_kind == "cron",
            "--timezone is only supported for cron schedules"
        );
        job.insert("timezone".to_owned(), Value::String(timezone.to_owned()));
        if request.schedule.is_none() && !paused {
            let expression = job
                .get("schedule")
                .and_then(|schedule| schedule.get("expr"))
                .and_then(Value::as_str)
                .context("cron job has no expression")?;
            let cron = CronExpression::parse(expression)
                .with_context(|| format!("invalid cron expression '{expression}'"))?;
            let next = cron
                .next_after(now, zone)
                .context("cannot recompute the next run for the new timezone")?;
            job.insert("next_run_at".to_owned(), json!(next.to_rfc3339()));
        }
    }
    if let Some(minutes) = request.grace_minutes {
        ensure!(
            (0..=1440).contains(&minutes),
            "--grace-minutes must be between 0 and 1440"
        );
        ensure!(
            job_kind == "cron",
            "--grace-minutes only applies to cron schedules"
        );
        job.insert("grace_minutes".to_owned(), json!(minutes));
    }
    if let Some(catch_up) = request.catch_up {
        job.insert("catch_up".to_owned(), json!(catch_up));
    }
    if let Some(wrap_response) = request.wrap_response {
        job.insert("wrap_response".to_owned(), json!(wrap_response));
    }
    let pin_model = if request.model.is_none() && request.pinned == Some(true) {
        Some(
            config
                .model
                .clone()
                .filter(|model| !model.trim().is_empty())
                .context("--pin requires a configured main model")?,
        )
    } else {
        None
    };
    let pin_provider = if request.model.is_none() && request.pinned == Some(true) {
        config.provider.clone()
    } else {
        None
    };
    let model_pin = request.model.as_deref().or(pin_model.as_deref());
    let provider_pin = request.provider.as_deref().or(pin_provider.as_deref());
    if request.pinned == Some(false) && request.model.is_none() {
        job.insert("model".to_owned(), Value::Null);
        job.insert("provider".to_owned(), Value::Null);
    } else {
        for (key, value) in [
            ("model", model_pin),
            ("provider", provider_pin),
            ("base_url", request.base_url.as_deref()),
        ] {
            if let Some(value) = value {
                let value = value.trim();
                job.insert(
                    key.to_owned(),
                    if value.is_empty() {
                        Value::Null
                    } else {
                        Value::String(value.to_owned())
                    },
                );
            }
        }
    }

    let existing_skills = job
        .get("skills")
        .and_then(Value::as_array)
        .map(|skills| {
            skills
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let final_skills = if request.clear_skills {
        Some(Vec::new())
    } else if let Some(skills) = &request.skills {
        Some(normalize_skills(skills))
    } else if !request.add_skills.is_empty() || !request.remove_skills.is_empty() {
        let removed = normalize_skills(&request.remove_skills);
        let mut skills = existing_skills
            .into_iter()
            .filter(|skill| !removed.contains(skill))
            .collect::<Vec<_>>();
        for skill in normalize_skills(&request.add_skills) {
            if !skills.contains(&skill) {
                skills.push(skill);
            }
        }
        Some(skills)
    } else {
        None
    };
    if let Some(skills) = final_skills {
        job.insert("skills".to_owned(), json!(skills));
        job.insert(
            "skill".to_owned(),
            skills
                .first()
                .map_or(Value::Null, |skill| Value::String(skill.clone())),
        );
    }

    let current_script = job
        .get("script")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|script| !script.is_empty())
        .map(str::to_owned);
    let script = request
        .script
        .as_deref()
        .map(str::trim)
        .map(|script| {
            if script.is_empty() {
                None
            } else {
                Some(script.to_owned())
            }
        })
        .unwrap_or(current_script);
    let no_agent = request.no_agent.unwrap_or_else(|| {
        job.get("no_agent")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    });
    ensure!(
        !no_agent || script.is_some(),
        "--no-agent requires --script"
    );
    if request.script.is_some() {
        job.insert(
            "script".to_owned(),
            script.clone().map_or(Value::Null, Value::String),
        );
    }
    if request.no_agent.is_some() {
        job.insert("no_agent".to_owned(), json!(no_agent));
    }
    let current_text = |key: &str| {
        job.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let merged_optional = |requested: Option<&str>, current: Option<String>| {
        requested
            .map(|value| {
                let value = value.trim();
                if value.is_empty() {
                    None
                } else {
                    Some(value.to_owned())
                }
            })
            .unwrap_or(current)
    };
    let monitor_script = merged_optional(
        request.monitor_script.as_deref(),
        current_text("monitor_script"),
    );
    let monitor_url = merged_optional(request.monitor_url.as_deref(), current_text("monitor_url"));
    ensure!(
        monitor_script.is_none() || monitor_url.is_none(),
        "use exactly one of --monitor-script or --monitor-url"
    );
    ensure!(
        !no_agent || (monitor_script.is_none() && monitor_url.is_none()),
        "monitor mode is incompatible with --no-agent"
    );
    let workdir = merged_optional(request.workdir.as_deref(), current_text("workdir"));
    if let Some(path) = &workdir {
        ensure!(path.starts_with('/'), "--workdir must be an absolute path");
    }
    let interpreter = merged_optional(request.interpreter.as_deref(), current_text("interpreter"));
    for (key, value) in [
        ("monitor_script", monitor_script),
        ("monitor_url", monitor_url),
        ("workdir", workdir),
        ("interpreter", interpreter),
    ] {
        if request_has_field(&request, key) {
            job.insert(key.to_owned(), value.map_or(Value::Null, Value::String));
        }
    }

    if let Some(continuity) = request.continuity {
        let mut refs = job
            .get("context_from")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if continuity {
            if !refs.iter().any(|item| item == "self") {
                refs.push("self".to_owned());
            }
        } else {
            refs.retain(|item| item != "self");
        }
        job.insert(
            "context_from".to_owned(),
            if refs.is_empty() {
                Value::Null
            } else {
                json!(refs)
            },
        );
    }
    for (key, value) in [
        ("failure_deliver", request.failure_deliver.as_deref()),
        ("reasoning_effort", request.reasoning_effort.as_deref()),
    ] {
        if let Some(value) = value {
            let value = value.trim();
            job.insert(
                key.to_owned(),
                if value.is_empty() {
                    Value::Null
                } else {
                    Value::String(value.to_owned())
                },
            );
        }
    }

    let old_kind = job
        .get("schedule")
        .and_then(|schedule| schedule.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let mut schedule_changed = false;
    if let Some(schedule) = request.schedule.as_deref() {
        let (parsed, display, next) = parse_schedule(schedule, now, zone)?;
        let new_kind = parsed["kind"].as_str().unwrap_or_default().to_owned();
        job.insert("schedule".to_owned(), parsed);
        job.insert(
            "schedule_display".to_owned(),
            Value::String(display.clone()),
        );
        schedule_changed = true;
        if !paused {
            if new_kind == "once" {
                let run_at = next.context("one-shot schedule has no run time")?;
                ensure!(
                    run_at >= now - Duration::seconds(120),
                    "one-shot run_at {} is outside the 120s grace window",
                    run_at.to_rfc3339()
                );
            }
            job.insert(
                "next_run_at".to_owned(),
                json!(next.map(|at| at.to_rfc3339())),
            );
        }
        if request.repeat.is_none() && old_kind != new_kind {
            let mut repeat = job.get("repeat").cloned().unwrap_or_else(|| json!({}));
            let times = repeat.get("times").cloned().unwrap_or(Value::Null);
            if new_kind == "once" && times.is_null() {
                repeat["times"] = json!(1);
            } else if new_kind != "once" && old_kind == "once" && times == json!(1) {
                repeat["times"] = Value::Null;
            }
            if !repeat.is_object() {
                repeat = json!({"times": Value::Null, "completed": 0});
            }
            repeat["completed"] = repeat.get("completed").cloned().unwrap_or(json!(0));
            job.insert("repeat".to_owned(), repeat);
        }
    }
    if let Some(times) = request.repeat {
        let mut repeat = job.get("repeat").cloned().unwrap_or_else(|| json!({}));
        if !repeat.is_object() {
            repeat = json!({"completed": 0});
        }
        repeat["times"] = if times > 0 { json!(times) } else { Value::Null };
        repeat["completed"] = repeat.get("completed").cloned().unwrap_or(json!(0));
        job.insert("repeat".to_owned(), repeat);
    }
    if schedule_changed && !paused {
        job.remove("pending_slot");
    }

    let name = job
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(&id)
        .to_owned();
    let display = job
        .get("schedule_display")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let next = job
        .get("next_run_at")
        .and_then(Value::as_str)
        .map(str::to_owned);
    save(root, &store)?;
    println!("Updated job: {id}");
    println!("  Name: {name}");
    println!("  Schedule: {display}");
    if !paused && let Some(next) = next {
        println!("  Next run: {next}");
    }
    Ok(())
}

/// Create one prompt-only job and append it to the profile's cron store.
pub fn create(root: &Path, request: CreateRequest) -> Result<()> {
    let config = ModelConfig::parse(&crate::profiles::read_config(root)?)
        .context("read profile model settings")?;
    let pinned_model = if request.pinned && request.model.is_none() {
        Some(
            config
                .model
                .clone()
                .filter(|model| !model.trim().is_empty())
                .context("--pin requires a configured main model")?,
        )
    } else {
        None
    };
    let pinned_provider = if request.pinned && request.model.is_none() {
        config.provider.clone()
    } else {
        None
    };
    let pinned_zone = request
        .timezone
        .as_deref()
        .map(str::trim)
        .filter(|zone| !zone.is_empty())
        .map(str::parse::<Tz>)
        .transpose()
        .context("job timezone must be a valid IANA timezone")?;
    let zone = pinned_zone
        .or_else(|| {
            config
                .timezone
                .as_deref()
                .and_then(|zone| zone.parse::<Tz>().ok())
        })
        .unwrap_or(Tz::UTC);
    let now = Utc::now().with_timezone(&zone).fixed_offset();
    let (schedule, display, next) = parse_schedule(&request.schedule, now, zone)?;
    ensure!(
        pinned_zone.is_none() || schedule["kind"] == "cron",
        "--timezone is only supported for cron schedules"
    );
    if let Some(minutes) = request.grace_minutes {
        ensure!(
            (0..=1440).contains(&minutes),
            "--grace-minutes must be between 0 and 1440"
        );
        ensure!(
            schedule["kind"] == "cron",
            "--grace-minutes only applies to cron schedules"
        );
    }
    let prompt = request
        .prompt
        .as_deref()
        .map(str::trim)
        .filter(|prompt| !prompt.is_empty())
        .context("a prompt is required; skills and scripts are not ported yet")?
        .to_owned();
    let name = request
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            prompt
                .chars()
                .take(50)
                .collect::<String>()
                .trim()
                .to_owned()
        });
    let deliver = request.deliver.as_deref().unwrap_or("local").trim();
    ensure!(
        deliver == "local",
        "only local cron delivery is ported; '{deliver}' is not supported"
    );
    ensure!(
        request.paused_reason.is_none() || request.paused,
        "--paused-reason requires --paused"
    );
    let paused_reason = request
        .paused_reason
        .as_deref()
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
        .map(str::to_owned);
    let repeat = request
        .repeat
        .filter(|times| *times > 0)
        .unwrap_or_else(|| if schedule["kind"] == "once" { 1 } else { 0 });
    let repeat = if repeat == 0 {
        Value::Null
    } else {
        json!(repeat)
    };
    if schedule["kind"] == "once" {
        let run_at = next.context("one-shot schedule has no run time")?;
        ensure!(
            run_at >= now - Duration::seconds(120),
            "one-shot run_at {} is outside the 120s grace window",
            run_at.to_rfc3339()
        );
    }

    let id = Uuid::new_v4().simple().to_string()[..12].to_owned();
    let created_at = now.to_rfc3339();
    let skills = normalize_skills(&request.skills);
    let script = request
        .script
        .as_deref()
        .map(str::trim)
        .filter(|script| !script.is_empty())
        .map(str::to_owned);
    ensure!(
        !request.no_agent || script.is_some(),
        "--no-agent requires --script"
    );
    let monitor_script = request
        .monitor_script
        .as_deref()
        .map(str::trim)
        .filter(|script| !script.is_empty())
        .map(str::to_owned);
    let monitor_url = request
        .monitor_url
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(str::to_owned);
    ensure!(
        monitor_script.is_none() || monitor_url.is_none(),
        "use exactly one of --monitor-script or --monitor-url"
    );
    ensure!(
        !request.no_agent || (monitor_script.is_none() && monitor_url.is_none()),
        "monitor mode is incompatible with --no-agent"
    );
    let workdir = request
        .workdir
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(str::to_owned);
    if let Some(path) = &workdir {
        ensure!(path.starts_with('/'), "--workdir must be an absolute path");
    }
    let interpreter = request
        .interpreter
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(str::to_owned);
    let failure_deliver = request
        .failure_deliver
        .as_deref()
        .map(str::trim)
        .filter(|target| !target.is_empty())
        .map(str::to_owned);
    let reasoning_effort = request
        .reasoning_effort
        .as_deref()
        .map(str::trim)
        .filter(|effort| !effort.is_empty())
        .map(str::to_owned);
    let mut job = json!({
        "id": id,
        "name": name,
        "prompt": prompt,
        "skills": skills,
        "skill": skills.first(),
        "model": null,
        "provider": null,
        "base_url": null,
        "script": script,
        "no_agent": request.no_agent,
        "monitor_script": monitor_script,
        "monitor_url": monitor_url,
        "monitor_state": null,
        "context_from": null,
        "schedule": schedule,
        "schedule_display": display,
        "repeat": {"times": repeat, "completed": 0},
        "enabled": !request.paused,
        "state": if request.paused { "paused" } else { "scheduled" },
        "paused_at": if request.paused { json!(created_at) } else { Value::Null },
        "paused_reason": if request.paused {
            json!(paused_reason.unwrap_or_else(|| "Created paused; awaiting operator approval.".to_owned()))
        } else {
            Value::Null
        },
        "created_at": created_at,
        "next_run_at": if request.paused { Value::Null } else { json!(next.map(|at| at.to_rfc3339())) },
        "last_run_at": null,
        "last_status": null,
        "last_error": null,
        "last_failure": null,
        "failure_streak": 0,
        "deliver": deliver,
        "origin": null,
        "enabled_toolsets": null,
        "workdir": workdir,
        "interpreter": interpreter,
    });
    if request.continuity {
        job["context_from"] = json!(["self"]);
    }
    if let Some(target) = failure_deliver {
        job["failure_deliver"] = Value::String(target);
    }
    if let Some(effort) = reasoning_effort {
        job["reasoning_effort"] = Value::String(effort);
    }
    if let Some(timezone) = request
        .timezone
        .as_deref()
        .map(str::trim)
        .filter(|zone| !zone.is_empty())
    {
        job["timezone"] = Value::String(timezone.to_owned());
    }
    if let Some(minutes) = request.grace_minutes {
        job["grace_minutes"] = json!(minutes);
    }
    if let Some(catch_up) = request.catch_up {
        job["catch_up"] = json!(catch_up);
    }
    if let Some(wrap_response) = request.wrap_response {
        job["wrap_response"] = json!(wrap_response);
    }
    let model_pin = request.model.as_deref().or(pinned_model.as_deref());
    let provider_pin = request.provider.as_deref().or(pinned_provider.as_deref());
    for (key, value) in [
        ("model", model_pin),
        ("provider", provider_pin),
        ("base_url", request.base_url.as_deref()),
    ] {
        if let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) {
            job[key] = Value::String(value.to_owned());
        }
    }
    let mut store = load_for_create(root)?;
    jobs_mut(&mut store)?.push(job.clone());
    save(root, &store)?;
    println!("Created job: {id}");
    println!("  Name: {name}");
    println!("  Schedule: {display}");
    if request.paused {
        println!("  Created PAUSED — resume to schedule, or explicitly run now.");
    } else if let Some(at) = job["next_run_at"].as_str() {
        println!("  Next run: {at}");
    }
    Ok(())
}

/// Remove one job by exact id or unique prefix.
pub fn remove(root: &Path, target: &str) -> Result<()> {
    let mut store = load(root)?;
    let jobs = jobs_mut(&mut store)?;
    let index = find_index(jobs, target)?;
    let removed = jobs.remove(index);
    let id = job_id(&removed).unwrap_or(target).to_owned();
    save(root, &store)?;
    let cleared = hermes_sqlite::clear_notepad(root, &id).context("clear the job notepad")?;
    println!("Removed cron job '{id}'.");
    if cleared > 0 {
        println!("Cleared {cleared} notepad key(s).");
    }
    Ok(())
}

/// Enable or disable one job by exact id or unique prefix.
pub fn set_enabled(root: &Path, target: &str, enabled: bool) -> Result<()> {
    let mut store = load(root)?;
    let jobs = jobs_mut(&mut store)?;
    let index = find_index(jobs, target)?;
    let job = jobs[index]
        .as_object_mut()
        .context("cron job entry must be an object")?;
    job.insert("enabled".to_owned(), Value::Bool(enabled));
    if !enabled {
        job.remove("paused_at");
        job.insert("state".to_owned(), Value::String("paused".to_owned()));
    } else {
        job.insert("state".to_owned(), Value::String("scheduled".to_owned()));
    }
    let id = job
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or(target)
        .to_owned();
    save(root, &store)?;
    println!(
        "{} cron job '{id}'.",
        if enabled { "Enabled" } else { "Disabled" }
    );
    Ok(())
}
/// Pause one job: disable it, stamp `paused_at` and mark it paused.
pub fn pause(root: &Path, target: &str) -> Result<()> {
    let mut store = load(root)?;
    let jobs = jobs_mut(&mut store)?;
    let index = find_index(jobs, target)?;
    let job = jobs[index]
        .as_object_mut()
        .context("cron job entry must be an object")?;
    ensure!(
        !matches!(
            job.get("state").and_then(Value::as_str),
            Some("completed" | "error")
        ),
        "cannot pause a finished cron job; resume it with --run-now or --at first"
    );
    job.insert("enabled".to_owned(), Value::Bool(false));
    job.insert("state".to_owned(), Value::String("paused".to_owned()));
    job.insert(
        "paused_at".to_owned(),
        Value::String(chrono::Utc::now().to_rfc3339()),
    );
    let id = job
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or(target)
        .to_owned();
    save(root, &store)?;
    println!("Paused cron job '{id}'.");
    Ok(())
}

/// Resume one job: enable it, clear the pause stamps and mark it scheduled. With `--at` or
/// `--run-now`, re-arm a completed one-shot as a fresh occurrence.
pub fn resume(root: &Path, target: &str, at: Option<&str>, run_now: bool) -> Result<()> {
    ensure!(
        !(at.is_some() && run_now),
        "use exactly one of --at or --run-now"
    );
    let mut store = load(root)?;
    let jobs = jobs_mut(&mut store)?;
    let index = find_index(jobs, target)?;
    let job = jobs[index]
        .as_object_mut()
        .context("cron job entry must be an object")?;
    let id = job
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or(target)
        .to_owned();
    if at.is_some() || run_now {
        ensure!(
            job.get("schedule")
                .and_then(|schedule| schedule.get("kind"))
                .and_then(Value::as_str)
                == Some("once"),
            "only one-shot jobs can be re-armed"
        );
        let config = ModelConfig::parse(&crate::profiles::read_config(root)?)
            .context("read profile model settings")?;
        let zone = config
            .timezone
            .as_deref()
            .map(str::parse::<Tz>)
            .transpose()
            .context("profile timezone must be a valid IANA timezone")?
            .unwrap_or(Tz::UTC);
        let now = Utc::now().with_timezone(&zone).fixed_offset();
        let schedule = if run_now {
            now.to_rfc3339()
        } else {
            at.unwrap_or_default().to_owned()
        };
        let (parsed, display, next) = parse_schedule(&schedule, now, zone)?;
        ensure!(
            parsed["kind"] == "once",
            "re-arm schedule must be a one-shot timestamp"
        );
        let run_at = next.context("one-shot schedule has no run time")?;
        ensure!(
            run_at >= now - Duration::seconds(120),
            "one-shot run_at {} is outside the 120s grace window",
            run_at.to_rfc3339()
        );
        job.insert("schedule".to_owned(), parsed);
        job.insert("schedule_display".to_owned(), Value::String(display));
        job.insert("next_run_at".to_owned(), json!(run_at.to_rfc3339()));
        job.insert("enabled".to_owned(), Value::Bool(true));
        job.insert("state".to_owned(), Value::String("scheduled".to_owned()));
        job.remove("paused_at");
        job.remove("paused_reason");
        job.remove("run_claim");
        job.remove("fire_claim");
        let mut repeat = job.get("repeat").cloned().unwrap_or_else(|| json!({}));
        repeat["completed"] = json!(0);
        job.insert("repeat".to_owned(), repeat);
        let name = job
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(&id)
            .to_owned();
        save(root, &store)?;
        println!("Re-armed job: {name} ({id})");
        println!("  Next run: {}", run_at.to_rfc3339());
        return Ok(());
    }
    job.insert("enabled".to_owned(), Value::Bool(true));
    job.insert("state".to_owned(), Value::String("scheduled".to_owned()));
    job.remove("paused_at");
    job.remove("paused_reason");
    if job.get("next_run_at").is_none_or(Value::is_null) {
        let config = ModelConfig::parse(&crate::profiles::read_config(root)?)
            .context("read profile model settings")?;
        let zone = config
            .timezone
            .as_deref()
            .map(str::parse::<Tz>)
            .transpose()
            .context("profile timezone must be a valid IANA timezone")?
            .unwrap_or(Tz::UTC);
        let now = Utc::now().with_timezone(&zone).fixed_offset();
        let schedule = job
            .get("schedule")
            .and_then(Value::as_object)
            .context("job has no schedule")?;
        let next = match schedule.get("kind").and_then(Value::as_str) {
            Some("once") => schedule
                .get("run_at")
                .and_then(Value::as_str)
                .map(str::to_owned),
            Some("interval") => schedule
                .get("minutes")
                .and_then(Value::as_i64)
                .filter(|minutes| *minutes > 0)
                .map(|minutes| (now + Duration::minutes(minutes)).to_rfc3339()),
            Some("cron") => {
                let expression = schedule
                    .get("expr")
                    .and_then(Value::as_str)
                    .context("cron job has no expression")?;
                let cron = CronExpression::parse(expression)
                    .with_context(|| format!("invalid cron expression '{expression}'"))?;
                let job_zone = job
                    .get("timezone")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|zone| !zone.is_empty())
                    .map(str::parse::<Tz>)
                    .transpose()
                    .context("stored job timezone is not a valid IANA timezone")?
                    .unwrap_or(zone);
                cron.next_after(now, job_zone)
                    .ok()
                    .map(|at| at.to_rfc3339())
            }
            _ => None,
        };
        if let Some(next) = next {
            job.insert("next_run_at".to_owned(), Value::String(next));
        }
    }
    save(root, &store)?;
    println!("Resumed cron job '{id}'.");
    Ok(())
}

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ListedJob {
    id: String,
    state: String,
    enabled: bool,
    name: String,
    schedule: String,
    next_run_at: String,
}

/// Read and render cron metadata for one profile. This path deliberately has no write or
/// scheduler dependencies: listing must not create directories or repair the Python store.
pub fn list(profile_root: &Path, include_all: bool, json: bool) -> Result<()> {
    let jobs = read_jobs(profile_root)?;
    let jobs = jobs
        .into_iter()
        .filter_map(normalize_job)
        .filter(|job| is_visible(job, include_all))
        .collect::<Vec<_>>();

    if json {
        println!("{}", serde_json::to_string(&jobs)?);
        return Ok(());
    }

    let profile = profile_root
        .parent()
        .filter(|parent| parent.file_name().is_some_and(|name| name == "profiles"))
        .and_then(|_| profile_root.file_name())
        .and_then(|name| name.to_str())
        .unwrap_or("default");
    if jobs.is_empty() {
        println!(
            "No scheduled jobs in profile '{profile}'.\nCreate one with 'hermes cron create ...' or the /cron command in chat."
        );
        return Ok(());
    }

    println!("Scheduled Jobs (profile: {profile})\n");
    for job in jobs {
        let badge = match job.state.as_str() {
            "paused" => "[paused]",
            "completed" => "[completed]",
            _ if job.enabled => "[active]",
            _ => "[disabled]",
        };
        println!(
            "  {} {badge}\n    Name:      {}\n    Schedule:  {}\n    Next run:  {}\n",
            job.id, job.name, job.schedule, job.next_run_at
        );
    }
    Ok(())
}

fn is_visible(job: &ListedJob, include_all: bool) -> bool {
    include_all || job.enabled || job.state == "paused"
}

pub(crate) fn read_jobs(profile_root: &Path) -> Result<Vec<Value>> {
    let cron_dir = PathBuf::from(profile_root).join("cron");
    let dir_metadata = match fs::symlink_metadata(&cron_dir) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).context("inspect profile cron directory"),
    };
    ensure!(
        dir_metadata.file_type().is_dir(),
        "profile cron path must be a real directory"
    );
    let path = cron_dir.join("jobs.json");
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).context("inspect cron jobs file"),
    };
    ensure!(
        metadata.file_type().is_file(),
        "cron jobs file must be a regular file"
    );
    let data: Value = serde_json::from_slice(&fs::read(&path).context("read cron jobs file")?)
        .context("parse cron jobs file")?;
    let jobs = match data {
        Value::Array(jobs) => jobs,
        Value::Object(mut root) => match root.remove("jobs") {
            None => Vec::new(),
            Some(Value::Array(jobs)) => jobs,
            Some(_) => anyhow::bail!("cron jobs field must be an array"),
        },
        _ => anyhow::bail!("cron jobs file must contain an object or array"),
    };
    Ok(jobs.into_iter().filter(Value::is_object).collect())
}

fn normalize_job(value: Value) -> Option<ListedJob> {
    let object = value.as_object()?;
    let enabled = object
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let stored = text(object.get("state")).trim().to_owned();
    let paused = stored == "paused"
        || object
            .get("paused_at")
            .is_some_and(|value| !value.is_null() && value != "");
    let state = if matches!(stored.as_str(), "completed" | "error") {
        stored
    } else if !enabled {
        if paused || stored.is_empty() {
            "paused".to_owned()
        } else {
            stored
        }
    } else if paused || stored.is_empty() {
        "scheduled".to_owned()
    } else {
        stored
    };

    let id = match object.get("id") {
        None | Some(Value::Null) => "unknown".to_owned(),
        value => text(value),
    };
    let prompt = text(object.get("prompt"));
    let name_value = text(object.get("name"));
    let name = name_value.trim();
    let name = if name.is_empty() {
        let fallback = if !prompt.is_empty() {
            prompt
        } else if let Some(skill) = first_skill(object) {
            skill
        } else if !text(object.get("script")).trim().is_empty() {
            text(object.get("script")).trim().to_owned()
        } else if !id.is_empty() {
            id.clone()
        } else {
            "cron job".to_owned()
        };
        let fallback = fallback
            .chars()
            .take(50)
            .collect::<String>()
            .trim()
            .to_owned();
        if fallback.is_empty() {
            "cron job".to_owned()
        } else {
            fallback
        }
    } else {
        name.to_owned()
    };
    let schedule = text(object.get("schedule_display"));
    let schedule = if !schedule.trim().is_empty() {
        schedule
    } else {
        match object.get("schedule") {
            Some(Value::Object(schedule)) => ["display", "value", "expr", "run_at"]
                .iter()
                .map(|key| text(schedule.get(*key)))
                .find(|value| !value.trim().is_empty())
                .unwrap_or_else(|| "?".to_owned()),
            Some(value) if !value.is_null() => value.to_string().trim_matches('"').to_owned(),
            _ => "?".to_owned(),
        }
    };
    let next_run_at = text(object.get("next_run_at"));
    Some(ListedJob {
        id,
        state,
        enabled,
        name,
        schedule,
        next_run_at: if next_run_at.trim().is_empty() {
            "?".to_owned()
        } else {
            next_run_at
        },
    })
}

fn first_skill(object: &serde_json::Map<String, Value>) -> Option<String> {
    let skills = match object.get("skills") {
        Some(Value::String(skill)) => vec![skill.clone()],
        Some(Value::Array(skills)) => skills.iter().map(|value| text(Some(value))).collect(),
        Some(Value::Null) | None => object
            .get("skill")
            .map(|skill| vec![text(Some(skill))])
            .unwrap_or_default(),
        Some(_) => Vec::new(),
    };
    skills
        .into_iter()
        .map(|skill| skill.trim().to_owned())
        .find(|skill| !skill.is_empty())
}

fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(value)) => value.clone(),
        Some(Value::Null) | None => String::new(),
        Some(value) => value.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{is_visible, normalize_job, read_jobs};
    use serde_json::json;

    #[test]
    fn selected_profile_reads_canonical_and_legacy_job_shapes() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("cron");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("jobs.json"), r#"{"jobs":[{"id":"j1"},null]}"#).unwrap();
        assert_eq!(read_jobs(tmp.path()).unwrap(), vec![json!({"id":"j1"})]);
        std::fs::write(dir.join("jobs.json"), r#"[{"id":"j2"}]"#).unwrap();
        assert_eq!(read_jobs(tmp.path()).unwrap(), vec![json!({"id":"j2"})]);
    }

    #[test]
    fn enabled_authoritatively_clears_stale_pause_and_disabled_jobs_are_paused() {
        let scheduled = normalize_job(json!({"id":"a", "enabled":true, "state":"paused"})).unwrap();
        let paused = normalize_job(json!({"id":"b", "enabled":false})).unwrap();
        assert_eq!(scheduled.state, "scheduled");
        assert_eq!(paused.state, "paused");
    }

    #[test]
    fn default_filter_keeps_enabled_and_paused_jobs_only() {
        let active = normalize_job(json!({"id":"a", "enabled":true})).unwrap();
        let paused = normalize_job(json!({"id":"b", "enabled":false, "state":"paused"})).unwrap();
        let completed =
            normalize_job(json!({"id":"c", "enabled":false, "state":"completed"})).unwrap();
        assert!(is_visible(&active, false));
        assert!(is_visible(&paused, false));
        assert!(!is_visible(&completed, false));
        assert!(is_visible(&completed, true));
    }

    #[test]
    fn missing_store_is_empty_without_creating_anything() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(read_jobs(tmp.path()).unwrap().is_empty());
        assert!(!tmp.path().join("cron").exists());
    }

    #[cfg(unix)]
    #[test]
    fn linked_cron_parent_is_rejected() {
        use std::os::unix::fs::symlink;

        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("profile");
        let elsewhere = tmp.path().join("other-profile-cron");
        std::fs::create_dir(&profile).unwrap();
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::write(
            elsewhere.join("jobs.json"),
            r#"{"jobs":[{"id":"foreign"}]}"#,
        )
        .unwrap();
        symlink(&elsewhere, profile.join("cron")).unwrap();

        let error = read_jobs(&profile).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("profile cron path must be a real directory")
        );
    }
}

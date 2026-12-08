//! `hermes checkpoints` — inspect and clear the profile's filesystem checkpoint store
//! (`agent/checkpoints/maintenance.py::store_status`, `clear_all`, `clear_legacy`).
//!
//! The store is a shared git repo under `<profile>/checkpoints/store` with per-project metadata in
//! `store/projects/*.json`; pre-v2 per-project shadow repos and `legacy-<ts>/` archives live beside
//! it. Pruning/GC and the confirmation prompt remain recorded gaps.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::Value;

const STORE_DIR: &str = "store";
const PROJECTS_DIR: &str = "projects";
const LEGACY_PREFIX: &str = "legacy-";
const REFS_PREFIX: &str = "refs/hermes";

pub(crate) fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut size = bytes as f64;
    for unit in ["KB", "MB", "GB"] {
        size /= 1024.0;
        if size < 1024.0 {
            return format!("{size:.1} {unit}");
        }
    }
    format!("{:.1} TB", size / 1024.0)
}

fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.is_dir() && !metadata.is_symlink() {
            total += dir_size(&path);
        } else if metadata.is_file() {
            total += metadata.len();
        }
    }
    total
}

fn age(stamp: Option<f64>) -> String {
    let Some(stamp) = stamp else {
        return "—".to_owned();
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64());
    let seconds = now - stamp;
    if seconds < 0.0 {
        "now".to_owned()
    } else if seconds < 60.0 {
        format!("{}s ago", seconds as i64)
    } else if seconds < 3600.0 {
        format!("{}m ago", (seconds / 60.0) as i64)
    } else if seconds < 86_400.0 {
        format!("{}h ago", (seconds / 3600.0) as i64)
    } else {
        format!("{}d ago", (seconds / 86_400.0) as i64)
    }
}

fn commits(store: &Path, hash: &str) -> u64 {
    let output = git_store(
        store,
        &["rev-list", "--count", &format!("{REFS_PREFIX}/{hash}")],
    );
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().parse().ok())
        .flatten()
        .unwrap_or(0)
}

fn git_store(store: &Path, args: &[&str]) -> std::process::Output {
    let bare = store.join("HEAD").is_file() && !store.join(".git").is_dir();
    let mut command = std::process::Command::new("git");
    if bare {
        command.arg(format!("--git-dir={}", store.display()));
    } else {
        command.arg("-C").arg(store);
    }
    command
        .args(args)
        .output()
        .unwrap_or_else(|_| std::process::Output {
            status: std::process::ExitStatus::default(),
            stdout: Vec::new(),
            stderr: Vec::new(),
        })
}

fn project_rows(base: &Path) -> Vec<(String, u64, Option<f64>, bool)> {
    let store = base.join(STORE_DIR);
    let Ok(entries) = fs::read_dir(store.join(PROJECTS_DIR)) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(meta) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let hash = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default();
        let workdir = meta.get("workdir").and_then(Value::as_str).unwrap_or("");
        let last_touch = meta.get("last_touch").and_then(Value::as_f64);
        let exists = !workdir.is_empty() && Path::new(workdir).exists();
        rows.push((
            workdir.to_owned(),
            commits(&store, hash),
            last_touch,
            exists,
        ));
    }
    rows.sort_by(|a, b| {
        b.2.unwrap_or(0.0)
            .partial_cmp(&a.2.unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    rows
}

fn legacy_archives(base: &Path) -> Vec<(String, u64)> {
    let Ok(entries) = fs::read_dir(base) else {
        return Vec::new();
    };
    let mut archives = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_dir()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(LEGACY_PREFIX))
        })
        .map(|path| {
            (
                path.file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or_default()
                    .to_owned(),
                dir_size(&path),
            )
        })
        .collect::<Vec<_>>();
    archives.sort_by(|a, b| a.0.cmp(&b.0));
    archives
}

fn checkpoint_base(root: &Path) -> PathBuf {
    root.join("checkpoints")
}

pub(crate) fn status(root: &Path, limit: usize) -> Result<()> {
    let base = checkpoint_base(root);
    println!("Checkpoint base: {}", base.display());
    if !base.is_dir() {
        println!("Total size:      0 B");
        println!("  store/         0 B");
        println!("  legacy-*       0 B");
        println!("Projects:        0");
        return Ok(());
    }
    let store_size = dir_size(&base.join(STORE_DIR));
    let archives = legacy_archives(&base);
    let legacy_size = archives.iter().map(|(_, size)| *size).sum::<u64>();
    let total = dir_size(&base);
    println!("Total size:      {}", format_bytes(total));
    println!("  store/         {}", format_bytes(store_size));
    println!("  legacy-*       {}", format_bytes(legacy_size));
    let projects = project_rows(&base);
    println!("Projects:        {}", projects.len());
    if !projects.is_empty() {
        println!();
        println!(
            "  {:<60}  {:>7}  {:>12}  STATE",
            "WORKDIR", "COMMITS", "LAST TOUCH"
        );
        for (workdir, commits, last_touch, exists) in projects.iter().take(limit) {
            let shown = if workdir.len() > 60 {
                format!("\u{2026}{}", &workdir[workdir.len() - 59..])
            } else {
                workdir.clone()
            };
            println!(
                "  {shown:<60}  {commits:>7}  {:>12}  {}",
                age(*last_touch),
                if *exists { "live" } else { "orphan" }
            );
        }
    }
    if !archives.is_empty() {
        println!();
        println!("Legacy archives ({}):", archives.len());
        for (name, size) in &archives {
            println!("  {name:<40}  {:>10}", format_bytes(*size));
        }
        println!();
        println!("Clear with: hermes checkpoints clear-legacy");
    }
    Ok(())
}

fn project_meta(store: &Path) -> Vec<(String, String, f64)> {
    let Ok(entries) = fs::read_dir(store.join(PROJECTS_DIR)) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(meta) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let hash = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default()
            .to_owned();
        let workdir = meta
            .get("workdir")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let last_touch = meta
            .get("last_touch")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        rows.push((hash, workdir, last_touch));
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    rows
}

pub(crate) fn prune(
    root: &Path,
    retention_days: i64,
    max_size_mb: i64,
    keep_orphans: bool,
    force: bool,
) -> Result<()> {
    let base = checkpoint_base(root);
    let delete_orphans = !keep_orphans;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64());
    let cutoff = if retention_days > 0 {
        now - retention_days as f64 * 86_400.0
    } else {
        0.0
    };
    if !base.is_dir() {
        println!("Pruning checkpoint store\u{2026}");
        println!("  retention_days:    {retention_days}");
        println!("  delete_orphans:    {delete_orphans}");
        println!("  max_total_size_mb: {max_size_mb}");
        println!();
        println!("Scanned:         0");
        println!("Deleted orphan:  0");
        println!("Deleted stale:   0");
        println!("Errors:          0");
        println!("Bytes reclaimed: 0 B");
        return Ok(());
    }
    let store = base.join(STORE_DIR);
    let projects = project_meta(&store);
    let orphans = projects
        .iter()
        .filter(|(_, workdir, _)| {
            delete_orphans && (workdir.is_empty() || !Path::new(workdir).exists())
        })
        .collect::<Vec<_>>();
    if !force && !orphans.is_empty() {
        println!(
            "This will permanently delete {} orphan checkpoint project(s) whose workdir is not currently reachable:",
            orphans.len()
        );
        println!();
        for (hash, workdir, _) in &orphans {
            println!(
                "  {}  ({} commit(s))",
                if workdir.is_empty() {
                    "(unknown)"
                } else {
                    workdir
                },
                commits(&store, hash)
            );
        }
        println!();
        println!("A workdir can be unreachable because the project was deleted,");
        println!("or because an external volume / network share / VPN is down.");
        println!("Pass --keep-orphans to prune stale entries only.");
        bail!("Aborted.");
    }

    println!("Pruning checkpoint store\u{2026}");
    println!("  retention_days:    {retention_days}");
    println!("  delete_orphans:    {delete_orphans}");
    println!("  max_total_size_mb: {max_size_mb}");
    println!();

    let size_before = dir_size(&base);
    let mut scanned = 0usize;
    let mut deleted_orphan = 0usize;
    let mut deleted_stale = 0usize;
    let mut errors = 0usize;
    let mut bytes_freed = 0u64;

    if retention_days > 0 {
        let Ok(entries) = fs::read_dir(&base) else {
            return Ok(());
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            if !name.starts_with(LEGACY_PREFIX) {
                continue;
            }
            let Ok(metadata) = path.metadata() else {
                continue;
            };
            let mtime = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0.0, |elapsed| elapsed.as_secs_f64());
            if mtime >= cutoff {
                continue;
            }
            let size = dir_size(&path);
            if fs::remove_dir_all(&path).is_ok() {
                bytes_freed += size;
                deleted_stale += 1;
            } else {
                errors += 1;
            }
        }
    }

    for (hash, workdir, last_touch) in &projects {
        scanned += 1;
        let orphan = delete_orphans && (workdir.is_empty() || !Path::new(workdir).exists());
        let stale = retention_days > 0 && *last_touch > 0.0 && *last_touch < cutoff;
        let reason = if orphan {
            Some("orphan")
        } else if stale {
            Some("stale")
        } else {
            None
        };
        let Some(reason) = reason else {
            continue;
        };
        let ref_name = format!("{REFS_PREFIX}/{hash}");
        let deleted = git_store(&store, &["update-ref", "-d", &ref_name])
            .status
            .success();
        if !deleted {
            errors += 1;
            continue;
        }
        let index = store.join("indexes").join(hash);
        if index.exists() {
            let _ = fs::remove_file(&index);
        }
        let meta = store.join(PROJECTS_DIR).join(format!("{hash}.json"));
        if meta.exists() {
            let _ = fs::remove_file(&meta);
        }
        if reason == "orphan" {
            deleted_orphan += 1;
        } else {
            deleted_stale += 1;
        }
    }

    let size_after = dir_size(&base);
    bytes_freed = bytes_freed.max(size_before.saturating_sub(size_after));
    println!("Scanned:         {scanned}");
    println!("Deleted orphan:  {deleted_orphan}");
    println!("Deleted stale:   {deleted_stale}");
    println!("Errors:          {errors}");
    println!("Bytes reclaimed: {}", format_bytes(bytes_freed));
    Ok(())
}

pub(crate) fn clear(root: &Path, force: bool) -> Result<()> {
    let base = checkpoint_base(root);
    if !base.exists() {
        println!("Nothing to clear — checkpoint base does not exist.");
        return Ok(());
    }
    let size = dir_size(&base);
    println!(
        "This will delete the ENTIRE checkpoint base at {}",
        base.display()
    );
    println!("  size:        {}", format_bytes(size));
    println!("  projects:    {}", project_rows(&base).len());
    println!("  legacy dirs: {}", legacy_archives(&base).len());
    println!();
    println!("All /rollback history for every working directory will be lost.");
    if !force {
        bail!("Aborted. Pass --force to confirm.");
    }
    fs::remove_dir_all(&base).context("clear the checkpoint base")?;
    println!("Cleared. Reclaimed {}.", format_bytes(size));
    Ok(())
}

pub(crate) fn clear_legacy(root: &Path, force: bool) -> Result<()> {
    let base = checkpoint_base(root);
    let archives = legacy_archives(&base);
    if archives.is_empty() {
        println!("No legacy archives to clear.");
        return Ok(());
    }
    let total = archives.iter().map(|(_, size)| *size).sum::<u64>();
    println!(
        "Found {} legacy archive(s), total {}:",
        archives.len(),
        format_bytes(total)
    );
    for (name, size) in &archives {
        println!("  {name:<40}  {:>10}", format_bytes(*size));
    }
    println!();
    println!(
        "Legacy archives hold pre-v2 per-project shadow repos, moved aside during the single-store migration."
    );
    println!("Delete when you're confident you don't need the old /rollback history.");
    if !force {
        bail!("Aborted. Pass --force to confirm.");
    }
    let mut freed = 0u64;
    let mut errors = 0usize;
    for (name, size) in &archives {
        match fs::remove_dir_all(base.join(name)) {
            Ok(()) => freed += size,
            Err(_) => errors += 1,
        }
    }
    println!(
        "Deleted {} archive(s), reclaimed {}.",
        archives.len() - errors,
        format_bytes(freed)
    );
    if errors > 0 {
        bail!("Could not delete {errors} archive(s).");
    }
    Ok(())
}

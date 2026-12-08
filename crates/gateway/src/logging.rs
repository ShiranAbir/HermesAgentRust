//! Append structured lines to a profile log file (used by the gateway API server).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use hermes_config::document as doc;

fn rotation_limits(root: &Path) -> (u64, usize) {
    let defaults = (5.0_f64, 3_i64);
    let (megabytes, backups) = fs::read_to_string(root.join("config.yaml"))
        .ok()
        .and_then(|text| doc::parse_document(&text).ok())
        .map_or(defaults, |config| {
            let megabytes = doc::get_path(&config, "logging.max_size_mb")
                .ok()
                .flatten()
                .and_then(|value| value.as_f64())
                .unwrap_or(defaults.0);
            let backups = doc::get_path(&config, "logging.backup_count")
                .ok()
                .flatten()
                .and_then(|value| value.as_i64())
                .unwrap_or(defaults.1);
            (megabytes, backups)
        });
    let bytes = if megabytes > 0.0 {
        (megabytes * 1_048_576.0) as u64
    } else {
        0
    };
    (bytes, backups.max(0) as usize)
}

fn rotated(path: &Path, generation: usize) -> PathBuf {
    PathBuf::from(format!("{}.{generation}", path.display()))
}

fn rotate(path: &Path, backups: usize) -> Result<()> {
    if backups == 0 {
        fs::write(path, b"").with_context(|| format!("truncate {}", path.display()))?;
        return Ok(());
    }
    for generation in (1..backups).rev() {
        let from = rotated(path, generation);
        if from.exists() {
            fs::rename(&from, rotated(path, generation + 1))
                .with_context(|| format!("rotate {}", from.display()))?;
        }
    }
    fs::rename(path, rotated(path, 1)).with_context(|| format!("rotate {}", path.display()))?;
    Ok(())
}

/// Append one line to `<profile>/logs/<log_name>.log`. Logging errors never fail the caller.
pub fn append(
    root: &Path,
    log_name: &str,
    level: &str,
    session: &str,
    message: &str,
) -> Result<()> {
    let dir = root.join("logs");
    fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let path = dir.join(format!("{log_name}.log"));
    let timestamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    let line = format!("{timestamp} {level} {log_name} session={session} {message}\n");
    let (max_bytes, backups) = rotation_limits(root);
    let current = fs::metadata(&path)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    if max_bytes > 0 && current > 0 && current + line.len() as u64 > max_bytes {
        rotate(&path, backups)?;
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .with_context(|| format!("open {}", path.display()))?;
    file.write_all(line.as_bytes())
        .with_context(|| format!("append {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn gateway_logs_rotate_at_the_configured_limit() {
        let temporary = TempDir::new().unwrap();
        let root = temporary.path();
        fs::write(
            root.join("config.yaml"),
            "logging:\n  max_size_mb: 0.0005\n  backup_count: 1\n",
        )
        .unwrap();
        let long = "z".repeat(300);
        append(root, "gateway", "INFO", "one", &long).unwrap();
        append(root, "gateway", "INFO", "two", &long).unwrap();
        assert!(root.join("logs/gateway.log.1").is_file());
    }
}

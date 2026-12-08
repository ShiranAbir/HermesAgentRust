//! Native media-delivery policy for gateway attachments.
//!
//! Ports the path-safety slice of upstream `gateway/platforms/base.py`
//! (`validate_media_delivery_path`) and `gateway/media_policy.py`: strict mode, the operator
//! allowlist, the system/home/profile credential denylist and the recency window. Remote sandbox
//! fetches, Docker path translation and connector download roots remain gaps.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use hermes_config::document as doc;
use serde_json::Value;

/// System prefixes where delivery is never allowed.
const DENIED_PREFIXES: [&str; 9] = [
    "/etc", "/proc", "/sys", "/dev", "/root", "/boot", "/var/log", "/var/lib", "/var/run",
];
/// Credential/config directories under the user's home.
const DENIED_HOME_SUBPATHS: [&str; 9] = [
    ".ssh",
    ".aws",
    ".gnupg",
    ".kube",
    ".docker",
    ".config",
    ".azure",
    ".gcloud",
    "Library/Keychains",
];
/// Credential stores at the profile root, denied per path.
const DENIED_PROFILE_PATHS: [&str; 27] = [
    "config.yaml",
    ".env",
    ".op.env",
    ".anthropic_oauth.json",
    "auth.json",
    "auth.lock",
    "auth/google_oauth.json",
    "credentials",
    "sessions",
    "sessions.sqlite3",
    "sessions.sqlite3-wal",
    "sessions.sqlite3-shm",
    "sessions.sqlite3-journal",
    "state.db",
    "state.db-wal",
    "state.db-journal",
    "kanban.db",
    "kanban.db-wal",
    "kanban.db-shm",
    "webapp",
    "vault",
    "webhook_subscriptions.json",
    "slack_tokens.json",
    "bws_cache.json",
    "op_cache.json",
    "photon-sidecar.json",
    "backend_migration",
];
/// Credential directories at the profile root.
const DENIED_PROFILE_DIRS: [&str; 11] = [
    "mcp-tokens",
    "pairing",
    "platforms/pairing",
    "whatsapp/session",
    "matrix/store",
    "browser-profile",
    "browser_auth",
    "browser-profiles",
    "chrome-debug",
    "bot-desktop",
    "home",
];
/// Cache subdirectories trusted unconditionally.
const CACHE_SUBDIRS: [&str; 6] = [
    "images",
    "audio",
    "videos",
    "documents",
    "screenshots",
    "generated",
];
const DEFAULT_RECENT_SECONDS: f64 = 600.0;

/// The gateway's media-delivery policy for one profile.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaPolicy {
    pub strict: bool,
    pub allow_dirs: Vec<PathBuf>,
    pub trust_recent: bool,
    pub trust_recent_seconds: f64,
    profile: PathBuf,
    home: Option<PathBuf>,
}

impl MediaPolicy {
    /// Parse `gateway.strict`, `gateway.media_delivery_allow_dirs`,
    /// `gateway.trust_recent_files` and `gateway.trust_recent_files_seconds` from config.yaml.
    pub fn from_config(source: &str, profile: &Path) -> Self {
        let config = doc::merged_config(source).unwrap_or(Value::Null);
        let field = |name: &str| {
            doc::get_path(&config, &format!("gateway.{name}"))
                .ok()
                .flatten()
                .cloned()
        };
        // An unparseable value must read fail-safe: strict on, recent-file trust off. A missing
        // key keeps the documented default (strict off, trust recent on).
        let flag = |value: Option<&Value>, default: bool, fail_safe: bool| match value {
            None => default,
            Some(Value::Bool(flag)) => *flag,
            Some(Value::String(text)) => {
                match text.trim().trim_matches('"').to_lowercase().as_str() {
                    "1" | "true" | "yes" | "on" => true,
                    "0" | "false" | "no" | "off" => false,
                    _ => fail_safe,
                }
            }
            _ => fail_safe,
        };
        let strict = flag(field("strict").as_ref(), false, true);
        let trust_recent = flag(field("trust_recent_files").as_ref(), true, false);
        let trust_recent_seconds = match field("trust_recent_files_seconds") {
            Some(Value::Number(number)) => number.as_f64().unwrap_or(DEFAULT_RECENT_SECONDS),
            Some(Value::String(text)) => text
                .trim()
                .parse::<f64>()
                .ok()
                .unwrap_or(DEFAULT_RECENT_SECONDS),
            _ => DEFAULT_RECENT_SECONDS,
        }
        .max(0.0);
        let allow_dirs = match field("media_delivery_allow_dirs") {
            Some(Value::String(text)) => text
                .split([':', ','])
                .map(str::trim)
                .filter(|entry| !entry.is_empty())
                .map(expand_tilde)
                .collect(),
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|entry| !entry.is_empty())
                .map(expand_tilde)
                .collect(),
            _ => Vec::new(),
        };
        Self {
            strict,
            allow_dirs,
            trust_recent,
            trust_recent_seconds,
            profile: profile.to_owned(),
            home: std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(PathBuf::from),
        }
    }

    /// The cache roots trusted unconditionally for this profile.
    pub fn cache_roots(&self) -> Vec<PathBuf> {
        CACHE_SUBDIRS
            .iter()
            .map(|subdir| self.profile.join("cache").join(subdir))
            .collect()
    }

    /// Validate a model-emitted media path; returns the resolved path when delivery is allowed.
    pub fn validate(&self, raw: &str, now: f64) -> Option<PathBuf> {
        let expanded = expand_tilde(raw.trim());
        if !expanded.is_absolute() {
            return None;
        }
        let resolved = fs::canonicalize(&expanded).ok()?;
        if !resolved.is_file() {
            return None;
        }
        if is_project_env_basename(&resolved) {
            return None;
        }
        for root in self
            .cache_roots()
            .into_iter()
            .chain(self.allow_dirs.iter().cloned())
        {
            if let Ok(root) = fs::canonicalize(root)
                && path_is_within(&resolved, &root)
            {
                return Some(resolved);
            }
        }
        if self.denied(&resolved) {
            return None;
        }
        if !self.strict {
            return Some(resolved);
        }
        let window = if self.trust_recent {
            self.trust_recent_seconds
        } else {
            0.0
        };
        if window > 0.0 && recently_produced(&resolved, now, window) {
            return Some(resolved);
        }
        None
    }

    fn denied(&self, path: &Path) -> bool {
        let canonical = |root: &Path| fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        for prefix in DENIED_PREFIXES {
            if path_is_within(path, &canonical(Path::new(prefix))) {
                return true;
            }
        }
        if let Some(home) = &self.home {
            for subpath in DENIED_HOME_SUBPATHS {
                if path_is_within(path, &canonical(&home.join(subpath))) {
                    return true;
                }
            }
        }
        let profile = canonical(&self.profile);
        if self.profile_is_credential_home(path, &profile) {
            return true;
        }
        // A named profile's siblings hold the same credential stores; deny them too.
        if let Some(parent) = profile.parent()
            && parent.file_name().and_then(|name| name.to_str()) == Some("profiles")
            && let Ok(entries) = fs::read_dir(parent)
        {
            for sibling in entries.flatten() {
                let sibling = canonical(&sibling.path());
                if sibling == profile {
                    continue;
                }
                if self.profile_is_credential_home(path, &sibling) {
                    return true;
                }
            }
        }
        false
    }

    fn profile_is_credential_home(&self, path: &Path, profile: &Path) -> bool {
        DENIED_PROFILE_PATHS
            .iter()
            .map(|relative| profile.join(relative))
            .chain(
                DENIED_PROFILE_DIRS
                    .iter()
                    .map(|relative| profile.join(relative)),
            )
            .any(|root| {
                let root = fs::canonicalize(&root).unwrap_or(root);
                path_is_within(path, &root)
            })
    }
}

fn expand_tilde(raw: &str) -> PathBuf {
    if raw == "~" {
        return std::env::var("HOME").map_or_else(|_| PathBuf::from(raw), PathBuf::from);
    }
    if let Some(rest) = raw.strip_prefix("~/")
        && let Ok(home) = std::env::var("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(raw)
}

fn path_is_within(path: &Path, root: &Path) -> bool {
    path == root || path.starts_with(root)
}

/// Project-local secret env files, judged on the resolved name.
fn is_project_env_basename(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(|name| {
            let lowered = name.to_ascii_lowercase();
            lowered == ".env"
                || lowered == ".op.env"
                || lowered == ".envrc"
                || lowered.starts_with(".env.")
        })
        .unwrap_or(false)
}

fn recently_produced(path: &Path, now: f64, window: f64) -> bool {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map(|elapsed| now - elapsed.as_secs_f64() <= window)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn policy(profile: &Path, source: &str) -> MediaPolicy {
        MediaPolicy::from_config(source, profile)
    }

    fn now() -> f64 {
        std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs_f64()
    }

    #[test]
    fn cache_files_and_operator_dirs_are_allowed() {
        let temporary = TempDir::new().unwrap();
        let profile = temporary.path();
        let cache = profile.join("cache/images");
        fs::create_dir_all(&cache).unwrap();
        let image = cache.join("out.png");
        fs::write(&image, b"png").unwrap();
        let operator = temporary.path().join("operator");
        fs::create_dir_all(&operator).unwrap();
        let report = operator.join("report.pdf");
        fs::write(&report, b"pdf").unwrap();
        let policy = policy(
            profile,
            &format!(
                "gateway:\n  strict: true\n  media_delivery_allow_dirs: {}\n",
                operator.display()
            ),
        );
        assert!(policy.strict);
        assert_eq!(
            policy.validate(image.to_str().unwrap(), now()),
            Some(fs::canonicalize(&image).unwrap())
        );
        assert_eq!(
            policy.validate(report.to_str().unwrap(), now()),
            Some(fs::canonicalize(&report).unwrap())
        );
    }

    #[test]
    fn env_files_and_system_paths_are_denied() {
        let temporary = TempDir::new().unwrap();
        let profile = temporary.path();
        let env = profile.join(".env");
        fs::write(&env, b"KEY=x").unwrap();
        let policy = policy(profile, "");
        assert_eq!(policy.validate(env.to_str().unwrap(), now()), None);
        assert_eq!(policy.validate("/etc/passwd", now()), None);
    }

    #[test]
    fn home_credentials_are_denied() {
        let temporary = TempDir::new().unwrap();
        let profile = temporary.path();
        let home = std::env::var("HOME").unwrap();
        let ssh = PathBuf::from(&home).join(".ssh");
        let policy = policy(profile, "");
        if ssh.is_dir() {
            let candidate = ssh.join("id_rsa");
            assert_eq!(policy.validate(candidate.to_str().unwrap(), now()), None);
        }
    }

    #[test]
    fn strict_mode_requires_recency_and_non_strict_allows_old_files() {
        let temporary = TempDir::new().unwrap();
        let profile = temporary.path();
        let file = temporary.path().join("artifact.bin");
        fs::write(&file, b"data").unwrap();
        let strict = policy(profile, "gateway:\n  strict: true\n");
        assert_eq!(
            strict.validate(file.to_str().unwrap(), now()),
            Some(fs::canonicalize(&file).unwrap())
        );
        assert_eq!(
            strict.validate(file.to_str().unwrap(), now() + 10_000.0),
            None
        );
        let relaxed = policy(profile, "");
        assert_eq!(
            relaxed.validate(file.to_str().unwrap(), now() + 10_000.0),
            Some(fs::canonicalize(&file).unwrap())
        );
    }

    #[test]
    fn profile_credential_stores_are_denied() {
        let temporary = TempDir::new().unwrap();
        let profile = temporary.path();
        let store = profile.join("sessions");
        fs::create_dir_all(&store).unwrap();
        let file = store.join("transcript.json");
        fs::write(&file, b"secret").unwrap();
        let policy = policy(profile, "");
        assert_eq!(policy.validate(file.to_str().unwrap(), now()), None);
    }
}

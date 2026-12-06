use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use tempfile::NamedTempFile;

const DEFAULT: &str = "default";
const ACTIVE_MARKER: &str = "active_profile";
const CONFIG_MARKER: &str = "config.yaml";
const SOUL_MARKER: &str = "SOUL.md";
const DISTRIBUTION_MARKER: &str = "distribution.yaml";
const MAX_SOUL_BYTES: u64 = 64 * 1024;

/// Read the selected profile's user-authored persona, if one is present.
/// Distribution profiles are intentionally unsupported until their manifest
/// ownership rules can be parsed with the same semantics as Python.
pub fn read_soul(root: &Path) -> Result<Option<String>> {
    let root = match fs::canonicalize(root) {
        Ok(root) => root,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("resolve selected profile directory"),
    };
    ensure!(root.is_dir(), "selected profile is not a directory");

    let path = root.join(SOUL_MARKER);
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("inspect profile SOUL.md"),
    };
    ensure!(
        metadata.file_type().is_file(),
        "profile SOUL.md must be a regular non-link file"
    );
    ensure!(
        metadata.len() <= MAX_SOUL_BYTES,
        "profile SOUL.md exceeds the 64 KiB limit"
    );

    let distribution = root.join(DISTRIBUTION_MARKER);
    match fs::symlink_metadata(&distribution) {
        Ok(_) => bail!("SOUL.md is unsupported for distribution profiles"),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("inspect profile distribution manifest"),
    }

    let file = open_soul_without_following_links(&path).context("open profile SOUL.md")?;
    ensure!(
        file.metadata()?.file_type().is_file(),
        "profile SOUL.md must be a regular non-link file"
    );
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_SOUL_BYTES + 1)
        .read_to_end(&mut bytes)
        .context("read profile SOUL.md")?;
    ensure!(
        bytes.len() as u64 <= MAX_SOUL_BYTES,
        "profile SOUL.md exceeds the 64 KiB limit"
    );
    let content = String::from_utf8(bytes).context("profile SOUL.md is not valid UTF-8")?;
    let content = content.trim();
    if content.is_empty() {
        return Ok(None);
    }
    Ok(Some(content.to_owned()))
}

#[cfg(unix)]
fn open_soul_without_following_links(path: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path)
}

#[cfg(not(unix))]
fn open_soul_without_following_links(path: &Path) -> io::Result<fs::File> {
    // On Windows cap-std's no-follow option opens the reparse point itself,
    // rather than following it to a potentially external persona.
    use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
    use cap_std::ambient_authority;
    use cap_std::fs::{Dir, OpenOptions};

    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("profile SOUL.md has no parent directory"))?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("profile SOUL.md has no filename"))?;
    let directory = Dir::open_ambient_dir(parent, ambient_authority())?;
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    directory
        .open_with(name, &options)
        .map(cap_std::fs::File::into_std)
}

pub fn read_config(root: &Path) -> Result<String> {
    let path = root.join(CONFIG_MARKER);
    match fs::symlink_metadata(&path) {
        Ok(metadata) => ensure!(
            metadata.file_type().is_file(),
            "profile config must be a regular file"
        ),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        Err(error) => return Err(error).context("inspect profile config"),
    }
    fs::read_to_string(&path).context("read profile config")
}

/// Persist `approvals.mode` in the profile's `config.yaml` (`set_config_value`).
///
/// Edits the text in place so comments survive; a shape it cannot edit safely
/// (`approvals: {}`, a non-mapping value) fails closed without writing.
pub fn set_approval_mode(root: &Path, mode: &str) -> Result<()> {
    set_config_value(root, "approvals", "mode", mode)
}

/// Persist `<section>.<key>: <value>` the same comment-preserving way.
pub fn set_config_value(root: &Path, section: &str, key: &str, mode: &str) -> Result<()> {
    let text = read_config(root)?;
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    // A document that is just an empty flow mapping (`{}`) is an empty config; block
    // sections appended after it would leave a mapping root followed by stray keys.
    let meaningful = |line: &String| !line.trim().is_empty() && !line.trim_start().starts_with('#');
    if lines.iter().filter(|line| meaningful(line)).count() == 1
        && let Some(at) = lines.iter().position(meaningful)
        && lines[at].trim() == "{}"
    {
        lines.remove(at);
    }
    ensure!(
        !lines.iter().any(|line| line.trim_start().starts_with('{')
            && line.len() == line.trim_start().len()),
        "config.yaml has a flow-style root mapping that cannot be edited safely"
    );
    let header = lines.iter().position(|line| {
        line.strip_prefix(&format!("{section}:")[..])
            .is_some_and(|rest| rest.trim().is_empty() || rest.trim_start().starts_with('#'))
    });
    let flow = lines.iter().position(|line| {
        line.strip_prefix(&format!("{section}:")[..])
            .is_some_and(|rest| {
                let rest = rest.trim();
                rest.starts_with('{') && rest.ends_with('}') && !rest.contains('#')
            })
    });
    if let Some(index) = flow {
        let inner = lines[index][section.len() + 1..].trim();
        let inner = &inner[1..inner.len() - 1];
        ensure!(
            !inner.contains(['{', '[', '"', '\'']),
            format!("{section} is not a plain mapping in config.yaml")
        );
        let mut entries: Vec<String> = inner
            .split(',')
            .map(|entry| entry.trim().to_owned())
            .filter(|entry| !entry.is_empty())
            .collect();
        match entries
            .iter()
            .position(|entry| entry.starts_with(&format!("{key}:")))
        {
            Some(at) => entries[at] = format!("{key}: {mode}"),
            None => entries.push(format!("{key}: {mode}")),
        }
        lines[index] = format!("{section}: {{{}}}", entries.join(", "));
    } else {
        edit_block(&mut lines, header, (section, key, mode))?;
    }
    verify(&lines.join("\n"), section, key, mode)?;
    write_config(root, &lines)
}

/// Remove `<section>.<key>` from a block-style section, keeping comments; absent is a no-op.
pub fn unset_config_value(root: &Path, section: &str, key: &str) -> Result<()> {
    let text = read_config(root)?;
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let Some(start) = lines.iter().position(|line| {
        line.strip_prefix(&format!("{section}:")[..])
            .is_some_and(|rest| rest.trim().is_empty() || rest.trim_start().starts_with('#'))
    }) else {
        return Ok(());
    };
    let end = lines[start + 1..]
        .iter()
        .position(|line| {
            let trimmed = line.trim_start();
            !trimmed.is_empty() && !trimmed.starts_with('#') && line.len() == trimmed.len()
        })
        .map_or(lines.len(), |offset| start + 1 + offset);
    let indent = lines[start + 1..end]
        .iter()
        .find(|line| !line.trim().is_empty() && !line.trim_start().starts_with('#'))
        .map_or(0, |line| line.len() - line.trim_start().len());
    let found = (start + 1..end).find(|&index| {
        lines[index].len() - lines[index].trim_start().len() == indent
            && lines[index].trim_start().starts_with(&format!("{key}:"))
    });
    if let Some(index) = found {
        // Drop the key's own nested lines too, in case its value was a mapping.
        let mut stop = index + 1;
        while stop < end
            && !lines[stop].trim().is_empty()
            && lines[stop].len() - lines[stop].trim_start().len() > indent
        {
            stop += 1;
        }
        lines.drain(index..stop);
        write_config(root, &lines)?;
    }
    Ok(())
}

/// Re-read the edited text with the real parser; a differing effective value is an error
/// and nothing is written.
fn verify(text: &str, section: &str, key: &str, value: &str) -> Result<()> {
    let effective = match (section, key) {
        ("memory", "write_approval") => hermes_config::memory::MemoryConfig::parse(text)
            .ok()
            .map(|config| config.write_approval.to_string()),
        ("approvals", "mode") => hermes_config::approval::ApprovalPolicy::parse(text)
            .ok()
            .map(|policy| format!("{:?}", policy.mode).to_lowercase()),
        ("model", "default") => hermes_config::model::ModelConfig::parse(text)
            .ok()
            .and_then(|config| config.model),
        ("model", "provider") => hermes_config::model::ModelConfig::parse(text)
            .ok()
            .and_then(|config| config.provider),
        _ => return Ok(()),
    };
    ensure!(
        effective.as_deref() == Some(value),
        format!(
            "{section}.{key} would read back as {} after the edit; config.yaml left unchanged",
            effective.as_deref().unwrap_or("unparseable")
        )
    );
    Ok(())
}

fn edit_block(
    lines: &mut Vec<String>,
    header: Option<usize>,
    (section, key, mode): (&str, &str, &str),
) -> Result<()> {
    let top_level_key = |line: &str| {
        let trimmed = line.trim_start();
        !trimmed.is_empty() && !trimmed.starts_with('#') && line.len() == trimmed.len()
    };
    match header {
        None => {
            ensure!(
                !lines
                    .iter()
                    .any(|line| line.starts_with(&format!("{section}:"))),
                format!("{section} is not a plain mapping in config.yaml")
            );
            lines.push(format!("{section}:"));
            lines.push(format!("  {key}: {mode}"));
        }
        Some(start) => {
            let end = lines[start + 1..]
                .iter()
                .position(|line| top_level_key(line))
                .map_or(lines.len(), |offset| start + 1 + offset);
            let child = lines[start + 1..end]
                .iter()
                .find(|line| !line.trim().is_empty() && !line.trim_start().starts_with('#'));
            let indent = child.map_or_else(
                || "  ".to_owned(),
                |line| line[..line.len() - line.trim_start().len()].to_owned(),
            );
            let existing = (start + 1..end).find(|&index| {
                lines[index].len() - lines[index].trim_start().len() == indent.len()
                    && lines[index].trim_start().starts_with(&format!("{key}:"))
            });
            match existing {
                Some(index) => lines[index] = format!("{indent}{key}: {mode}"),
                None => lines.insert(start + 1, format!("{indent}{key}: {mode}")),
            }
        }
    }
    Ok(())
}

fn write_config(root: &Path, lines: &[String]) -> Result<()> {
    let mut updated = lines.join("\n");
    updated.push('\n');
    let path = root.join(CONFIG_MARKER);
    if let Ok(metadata) = fs::symlink_metadata(&path) {
        ensure!(
            metadata.file_type().is_file(),
            "profile config must be a regular file"
        );
    }
    let mut staged = tempfile::NamedTempFile::new_in(root).context("stage profile config")?;
    io::Write::write_all(&mut staged, updated.as_bytes()).context("write profile config")?;
    staged
        .persist(&path)
        .map_err(|error| error.error)
        .context("replace profile config")?;
    Ok(())
}

pub struct Profiles {
    root: PathBuf,
    pinned: Option<String>,
}

pub struct ProfileShowDetails {
    pub name: String,
    pub path: PathBuf,
    pub has_env: bool,
    pub has_soul: bool,
}

impl Profiles {
    pub fn state_root(&self) -> &Path {
        &self.root
    }

    pub fn at(launch: PathBuf) -> Result<Self> {
        if let Some(parent) = launch.parent()
            && parent.file_name().is_some_and(|name| name == "profiles")
            && let Some(root) = parent.parent()
        {
            let raw = launch
                .file_name()
                .and_then(|name| name.to_str())
                .context("invalid launch profile directory")?;
            let name = normalize(raw)?;
            ensure!(
                name == raw && name != DEFAULT,
                "invalid launch profile directory"
            );
            return Ok(Self {
                root: if root.as_os_str().is_empty() {
                    PathBuf::from(".")
                } else {
                    root.to_path_buf()
                },
                pinned: Some(name),
            });
        }
        Ok(Self {
            root: launch,
            pinned: None,
        })
    }

    pub fn select(&self, explicit: Option<&str>) -> Result<PathBuf> {
        let root = if let Some(name) = explicit.or(self.pinned.as_deref()) {
            self.resolve(&normalize(name)?)?
        } else {
            self.resolve(&self.active()?)?
        };
        hermes_config::credentials::activate(&root);
        Ok(root)
    }

    pub fn show_details(&self, name: &str) -> Result<ProfileShowDetails> {
        let name = normalize(name)?;
        let path = self.resolve(&name)?;
        Ok(ProfileShowDetails {
            name,
            has_env: regular_file(&path.join(".env")),
            has_soul: regular_file(&path.join("SOUL.md")),
            path,
        })
    }

    pub fn create(&self, name: &str) -> Result<PathBuf> {
        let name = normalize(name)?;
        ensure!(name != DEFAULT, "default is the built-in profile");
        fs::create_dir_all(self.root.join("profiles"))?;
        let path = self.named_base()?.join(&name);

        #[cfg(unix)]
        let created = {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&path)
        };
        #[cfg(not(unix))]
        let created = fs::create_dir(&path);
        created.with_context(|| format!("create profile {name}"))?;

        if let Err(error) = initialize(&path) {
            let _ = fs::remove_dir(&path);
            return Err(error).with_context(|| format!("initialize profile {name}"));
        }

        Ok(path)
    }

    pub fn set_active(&self, name: &str) -> Result<()> {
        let name = normalize(name)?;
        self.resolve(&name)?;
        fs::create_dir_all(&self.root)?;
        let marker = self.root.join(ACTIVE_MARKER);
        if name == DEFAULT {
            match fs::remove_file(marker) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        } else {
            let mut tmp = NamedTempFile::new_in(&self.root)?;
            writeln!(tmp, "{name}")?;
            tmp.persist(marker).context("replace active profile")?;
        }
        Ok(())
    }

    pub fn list(&self, explicit: Option<&str>) -> Result<Vec<(String, bool)>> {
        let active = if let Some(name) = explicit.or(self.pinned.as_deref()) {
            let name = normalize(name)?;
            self.resolve(&name)?;
            name
        } else {
            self.active()?
        };
        let mut names = vec![DEFAULT.to_owned()];
        if self.root.join("profiles").try_exists()? {
            for entry in fs::read_dir(self.named_base()?)? {
                let entry = entry?;
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                if name != DEFAULT
                    && normalize(&name).is_ok_and(|normalized| normalized == name)
                    && entry.file_type()?.is_dir()
                    && regular_file(&entry.path().join(CONFIG_MARKER))
                {
                    names.push(name);
                }
            }
        }
        let active = if names.contains(&active) {
            active
        } else {
            writeln!(
                io::stderr().lock(),
                "Warning: saved profile '{active}' is unavailable. Listing from default."
            )?;
            DEFAULT.to_owned()
        };
        names[1..].sort_unstable();
        Ok(names
            .into_iter()
            .map(|name| {
                let selected = name == active;
                (name, selected)
            })
            .collect())
    }

    fn active(&self) -> Result<String> {
        let marker = self.root.join(ACTIVE_MARKER);
        match fs::symlink_metadata(&marker) {
            Ok(metadata) => ensure!(
                metadata.file_type().is_file(),
                "active profile marker must be a regular file"
            ),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(DEFAULT.to_owned()),
            Err(error) => return Err(error).context("inspect active profile"),
        }
        let value = match fs::read_to_string(marker) {
            Ok(value) => value,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::InvalidData
                ) =>
            {
                return Ok(DEFAULT.to_owned());
            }
            Err(error) => return Err(error).context("read active profile"),
        };
        let value = value.trim_start_matches('\u{feff}').trim();
        if value.is_empty() {
            Ok(DEFAULT.to_owned())
        } else {
            normalize(value).context("invalid active profile")
        }
    }

    fn named_base(&self) -> Result<PathBuf> {
        let root = fs::canonicalize(&self.root)?;
        let expected = root.join("profiles");
        let resolved = fs::canonicalize(&expected)?;
        ensure!(
            resolved == expected,
            "profiles directory must stay inside the state root"
        );
        Ok(resolved)
    }

    fn resolve(&self, name: &str) -> Result<PathBuf> {
        if name == DEFAULT {
            return Ok(self.root.clone());
        }
        let missing = || {
            format!("profile {name} is unavailable. Create it with hermes profile create {name}")
        };
        let expected = self.named_base().with_context(missing)?.join(name);
        let resolved = fs::canonicalize(&expected).with_context(missing)?;
        ensure!(
            resolved == expected
                && resolved.is_dir()
                && regular_file(&resolved.join(CONFIG_MARKER)),
            "{}",
            missing()
        );
        Ok(resolved)
    }
}

fn initialize(path: &Path) -> Result<()> {
    let mut tmp = NamedTempFile::new_in(path)?;
    writeln!(tmp, "{{}}")?;
    tmp.persist_noclobber(path.join(CONFIG_MARKER))?;
    Ok(())
}

fn regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_file())
}

fn normalize(name: &str) -> Result<String> {
    let name = name.trim().to_lowercase();
    let bytes = name.as_bytes();
    if bytes.len() > 64
        || !bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        || !bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        || matches!(name.as_str(), "hermes" | "test" | "tmp" | "root" | "sudo")
    {
        bail!(
            "invalid profile name. Use a nonreserved name of up to 64 letters, numbers, hyphens or underscores"
        );
    }
    Ok(name)
}

#[cfg(test)]
mod soul_tests {
    use super::read_soul;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn reads_utf8_and_ignores_missing_or_blank_personas() {
        let dir = tempdir().unwrap();
        assert_eq!(read_soul(dir.path()).unwrap(), None);
        fs::write(dir.path().join("SOUL.md"), "  \n \t").unwrap();
        assert_eq!(read_soul(dir.path()).unwrap(), None);
        fs::write(dir.path().join("SOUL.md"), "  Keep answers brief.\n").unwrap();
        assert_eq!(
            read_soul(dir.path()).unwrap().as_deref(),
            Some("Keep answers brief.")
        );
    }

    #[test]
    fn rejects_links_invalid_utf8_oversize_and_distribution_personas() {
        let dir = tempdir().unwrap();
        let soul = dir.path().join("SOUL.md");
        fs::write(&soul, [0xff, 0xfe]).unwrap();
        assert!(read_soul(dir.path()).is_err());
        fs::write(&soul, vec![b'a'; 65 * 1024]).unwrap();
        assert!(read_soul(dir.path()).is_err());

        let outside = dir.path().join("outside.md");
        fs::write(&outside, "outside persona").unwrap();
        fs::remove_file(&soul).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, &soul).unwrap();
            assert!(read_soul(dir.path()).is_err());
            fs::remove_file(&soul).unwrap();
        }
        fs::write(&soul, "third party persona").unwrap();
        fs::write(dir.path().join("distribution.yaml"), "distribution-owned").unwrap();
        assert!(read_soul(dir.path()).is_err());
    }
}

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use tempfile::NamedTempFile;

const DEFAULT: &str = "default";
const ACTIVE_MARKER: &str = "active_profile";
const CONFIG_MARKER: &str = "config.yaml";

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
        if let Some(name) = explicit.or(self.pinned.as_deref()) {
            return self.resolve(&normalize(name)?);
        }
        self.resolve(&self.active()?)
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

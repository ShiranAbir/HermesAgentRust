use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read, Seek, Write};
use std::path::{Component, Path, PathBuf};

#[cfg(unix)]
use cap_fs_ext::OpenOptionsSyncExt;
use cap_fs_ext::{DirExt, FollowSymlinks, MetadataExt, OpenOptionsFollowExt};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, DirBuilder, OpenOptions};
use tokio_util::sync::CancellationToken;

pub const STAGING: &str = ".hermes-stage";

pub struct Workspace {
    root: Dir,
    path: PathBuf,
}

pub enum WorkspaceRead {
    File(Vec<u8>),
    Directory { path: PathBuf, handle: Dir },
}

pub enum SearchRoot {
    Directory(Dir),
    File {
        parent: Dir,
        name: std::ffi::OsString,
    },
}

impl Workspace {
    pub fn open(path: &Path, state: &Path) -> io::Result<Self> {
        let workspace = path.canonicalize()?;
        #[cfg(target_os = "linux")]
        if ["/dev", "/proc", "/sys"]
            .iter()
            .any(|root| workspace.starts_with(root))
        {
            return Err(scope_error(
                "device and process directories cannot be workspaces",
            ));
        }
        fs::create_dir_all(state)?;
        let state = state.canonicalize()?;
        if overlaps(&workspace, &state) {
            return Err(scope_error("workspace and Hermes state must be separate"));
        }
        Ok(Self {
            root: Dir::open_ambient_dir(&workspace, ambient_authority())?,
            path: workspace,
        })
    }

    pub fn relative_path(raw: &str) -> io::Result<PathBuf> {
        if raw.is_empty() {
            return Err(scope_error("expected a path inside the workspace"));
        }
        let mut path = PathBuf::new();
        for component in Path::new(raw).components() {
            match component {
                Component::CurDir => {}
                Component::Normal(part) if permitted_component(part) => path.push(part),
                _ => return Err(scope_error("expected a relative path inside the workspace")),
            }
        }
        Ok(path)
    }

    pub fn read(&self, path: &Path, limit: u64) -> io::Result<WorkspaceRead> {
        let Some((directories, name)) = self.parent_and_name(path, None)? else {
            return Ok(WorkspaceRead::Directory {
                path: self.path.clone(),
                handle: self.root.try_clone()?,
            });
        };
        let metadata = directories.symlink_metadata(name)?;
        if metadata.is_dir() {
            return Ok(WorkspaceRead::Directory {
                path: self.path.join(path),
                handle: directories.open_dir_nofollow(name)?,
            });
        }
        if !metadata.is_file() {
            return Err(scope_error(
                "expected an unlinked regular file or directory",
            ));
        }
        read_regular(&directories, name, limit).map(WorkspaceRead::File)
    }

    pub fn search_root(&self, path: &Path) -> io::Result<SearchRoot> {
        let Some((directory, name)) = self.parent_and_name(path, None)? else {
            return self.root.try_clone().map(SearchRoot::Directory);
        };
        let metadata = directory.symlink_metadata(name)?;
        if metadata.is_dir() {
            return directory.open_dir_nofollow(name).map(SearchRoot::Directory);
        }
        if metadata.is_file() {
            return Ok(SearchRoot::File {
                parent: directory,
                name: name.to_owned(),
            });
        }
        Err(scope_error("expected a regular file or directory"))
    }

    pub fn create_file(
        &self,
        path: &Path,
        bytes: &[u8],
        cancel: &CancellationToken,
    ) -> io::Result<PathBuf> {
        let (parent, name) = self
            .parent_and_name(path, Some(cancel))?
            .ok_or_else(|| scope_error("expected a workspace file path"))?;
        match parent.symlink_metadata(name) {
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "file already exists",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let builder = DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use cap_std::fs::DirBuilderExt;
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        match parent.create_dir_with(STAGING, &builder) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        let staging = parent.open_dir_nofollow(STAGING)?;
        let temp = cap_tempfile::TempDir::new_in(&staging)?;
        let mut options = OpenOptions::new();
        options
            .read(true)
            .write(true)
            .create_new(true)
            .follow(FollowSymlinks::No);
        #[cfg(unix)]
        {
            use cap_std::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut staged = temp.open_with("contents", &options)?;
        staged.write_all(bytes)?;
        staged.sync_all()?;
        staged.rewind()?;
        let mut verified = Vec::with_capacity(bytes.len());
        staged
            .take(bytes.len() as u64 + 1)
            .read_to_end(&mut verified)?;
        if verified != bytes {
            return Err(io::Error::other("staged file failed verification"));
        }
        if cancel.is_cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "file write cancelled",
            ));
        }
        temp.hard_link("contents", &parent, name)?;
        Ok(self.path.join(path))
    }

    fn parent_and_name<'a>(
        &self,
        path: &'a Path,
        create_missing: Option<&CancellationToken>,
    ) -> io::Result<Option<(Dir, &'a OsStr)>> {
        let mut components = path.components();
        let Some(name) = components.next_back() else {
            return Ok(None);
        };
        let mut directory = self.root.try_clone()?;
        for component in components {
            let name = component.as_os_str();
            directory = match directory.open_dir_nofollow(name) {
                Ok(child) => child,
                Err(error)
                    if error.kind() == io::ErrorKind::NotFound && create_missing.is_some() =>
                {
                    if create_missing.is_some_and(CancellationToken::is_cancelled) {
                        return Err(io::Error::new(
                            io::ErrorKind::Interrupted,
                            "file write cancelled",
                        ));
                    }
                    match directory.create_dir(name) {
                        Ok(()) => {}
                        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                        Err(error) => return Err(error),
                    }
                    directory.open_dir_nofollow(name)?
                }
                Err(error) => return Err(error),
            };
        }
        Ok(Some((directory, name.as_os_str())))
    }
}

pub fn read_regular(directory: &Dir, name: &OsStr, limit: u64) -> io::Result<Vec<u8>> {
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    #[cfg(unix)]
    options.nonblock(true);
    let file = directory.open_with(name, &options)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.nlink() != 1 {
        return Err(scope_error("expected an unlinked regular file"));
    }
    if metadata.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "file exceeds the supported read size",
        ));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "file exceeds the supported read size",
        ));
    }
    Ok(bytes)
}

pub fn permitted_component(part: &OsStr) -> bool {
    let Some(part) = part.to_str() else {
        return false;
    };
    let part = part.to_lowercase().replace('ſ', "s");
    if part.contains('\0') {
        return false;
    }
    if matches!(
        part.as_str(),
        ".hermes"
            | STAGING
            | ".ssh"
            | ".aws"
            | ".gnupg"
            | ".git"
            | ".env"
            | ".env.local"
            | ".env.development"
            | ".env.production"
            | ".env.test"
            | ".env.staging"
            | ".envrc"
    ) {
        return false;
    }
    #[cfg(windows)]
    {
        windows_file_name(&part)
    }
    #[cfg(not(windows))]
    {
        true
    }
}

#[cfg(windows)]
fn windows_file_name(part: &str) -> bool {
    if part.contains(':') || part.ends_with(['.', ' ']) {
        return false;
    }
    let base = part.split('.').next().unwrap_or_default();
    !matches!(base, "con" | "prn" | "aux" | "nul" | "conin$" | "conout$")
        && !((base.starts_with("com") || base.starts_with("lpt"))
            && matches!(
                base.get(3..),
                Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
            ))
}

fn overlaps(workspace: &Path, state: &Path) -> bool {
    #[cfg(any(windows, target_os = "macos"))]
    let (workspace_key, state_key) = (
        PathBuf::from(workspace.to_string_lossy().to_lowercase()),
        PathBuf::from(state.to_string_lossy().to_lowercase()),
    );
    #[cfg(any(windows, target_os = "macos"))]
    let (workspace, state) = (&workspace_key, &state_key);
    workspace.starts_with(state) || state.starts_with(workspace)
}

fn scope_error(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

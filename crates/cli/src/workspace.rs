use std::borrow::Cow;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read, Seek, Write};
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

#[cfg(unix)]
use cap_fs_ext::OpenOptionsSyncExt;
use cap_fs_ext::{DirExt, FollowSymlinks, MetadataExt, OpenOptionsFollowExt};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, DirBuilder, File, Metadata, OpenOptions, Permissions};
use cap_std::time::SystemTime;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

mod read_state;

use read_state::ReadState;

pub const STAGING: &str = ".hermes-stage";

pub struct Workspace {
    root: Dir,
    path: PathBuf,
    reads: Mutex<ReadState>,
}

pub enum WorkspaceRead {
    File(FileSnapshot),
    Directory { path: PathBuf, handle: Dir },
}

pub enum WorkspaceWrite {
    Written { path: PathBuf, bytes_written: usize },
    NeedsRead(PathBuf),
    Stale(PathBuf),
}

pub struct FileSnapshot {
    pub bytes: Vec<u8>,
    stamp: Option<FileStamp>,
    permissions: Permissions,
}

struct Publication<'a> {
    path: &'a Path,
    parent: Dir,
    name: &'a OsStr,
    bytes: &'a [u8],
    existing: Option<(FileVersion, Permissions)>,
    record_baseline: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    device: u64,
    inode: u64,
    length: u64,
    modified: SystemTime,
}

impl FileStamp {
    fn from_metadata(metadata: &Metadata) -> Option<Self> {
        if !metadata.is_file() || metadata.nlink() != 1 {
            return None;
        }
        Some(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            length: metadata.len(),
            modified: metadata.modified().ok()?,
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct FileVersion {
    stamp: FileStamp,
    digest: [u8; 32],
}

impl FileSnapshot {
    pub(crate) fn version(&self) -> Option<FileVersion> {
        let stamp = self.stamp.as_ref()?;
        Some(FileVersion {
            stamp: *stamp,
            digest: Sha256::digest(&self.bytes).into(),
        })
    }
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
            reads: Mutex::default(),
        })
    }

    /// The canonical workspace directory.
    pub fn root_path(&self) -> &Path {
        &self.path
    }

    /// Forget read/write baselines that are specific to the current conversation.
    pub(crate) fn reset_session_state(&self) -> io::Result<()> {
        let mut reads = self
            .reads
            .lock()
            .map_err(|_| io::Error::other("workspace read state is unavailable"))?;
        *reads = ReadState::default();
        Ok(())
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
        read_snapshot(&directories, name, limit).map(WorkspaceRead::File)
    }

    pub fn record_read(
        &self,
        path: &Path,
        version: FileVersion,
        range: Range<usize>,
        total_lines: usize,
    ) {
        if let Ok(mut reads) = self.reads.lock() {
            reads.record(path, version, range, total_lines);
        }
    }

    pub fn repeated_read(
        &self,
        path: &Path,
        offset: i64,
        limit: usize,
        version: &FileVersion,
    ) -> Option<usize> {
        self.reads.lock().ok()?.repeat(path, offset, limit, version)
    }

    pub fn remember_read(&self, path: &Path, offset: i64, limit: usize, version: FileVersion) {
        if let Ok(mut reads) = self.reads.lock() {
            reads.remember_page(path, offset, limit, version);
        }
    }

    pub fn reset_read_hits(&self) {
        if let Ok(mut reads) = self.reads.lock() {
            reads.reset_repeat_hits();
        }
    }

    /// Upstream `file_state.check_stale` for one path of this task: a model
    /// facing warning when the file changed on disk since it was last read or
    /// written, or was last read only in part. A never-read file has none.
    pub fn stale_warning(&self, path: &Path) -> Option<String> {
        let (modified, partial) = self.reads.lock().ok()?.seen(path)?;
        let (parent, name) = self.parent_and_name(path, None).ok()??;
        let current = parent
            .symlink_metadata(name)
            .ok()?
            .modified()
            .ok()?
            .into_std();
        let resolved = self.path.join(path).display().to_string();
        if current != modified {
            return Some(format!(
                "{resolved} was modified since you last read it on disk (external edit or unrecorded writer). Re-read the file before writing."
            ));
        }
        partial.then(|| {
            format!(
                "{resolved} was last read with offset/limit pagination (partial view). Read the remaining pages, or use patch, before overwriting it."
            )
        })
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

    pub fn write_file(
        &self,
        path: &Path,
        bytes: &[u8],
        limit: u64,
        cancel: &CancellationToken,
    ) -> io::Result<WorkspaceWrite> {
        check_cancelled(cancel)?;
        let (parent, name) = self
            .parent_and_name(path, Some(cancel))?
            .ok_or_else(|| scope_error("expected a workspace file path"))?;
        let resolved = self.path.join(path);
        let (existing, bytes) = match parent.symlink_metadata(name) {
            Ok(metadata) => {
                if !metadata.is_file() || metadata.nlink() != 1 {
                    return Err(scope_error("expected an unlinked regular file"));
                }
                let baseline = self
                    .reads
                    .lock()
                    .map_err(|_| io::Error::other("workspace read tracking unavailable"))?
                    .baseline(path)
                    .cloned();
                let Some(baseline) = baseline else {
                    return Ok(WorkspaceWrite::NeedsRead(resolved));
                };
                let snapshot = read_snapshot(&parent, name, limit)?;
                if snapshot.version().as_ref() != Some(&baseline) {
                    return Ok(WorkspaceWrite::Stale(resolved));
                }
                (
                    Some((baseline, snapshot.permissions)),
                    preserve_text_layout(&snapshot.bytes, bytes),
                )
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => (None, Cow::Borrowed(bytes)),
            Err(error) => return Err(error),
        };
        self.publish(
            Publication {
                path,
                parent,
                name,
                bytes: bytes.as_ref(),
                existing,
                record_baseline: true,
            },
            limit,
            cancel,
        )
    }

    pub fn resolved_path(&self, path: &Path) -> PathBuf {
        self.path.join(path)
    }

    /// Remove a regular file only while it still matches the read snapshot.
    pub fn remove_snapshot(
        &self,
        path: &Path,
        snapshot: &FileSnapshot,
        limit: u64,
        cancel: &CancellationToken,
    ) -> io::Result<WorkspaceWrite> {
        check_cancelled(cancel)?;
        let resolved = self.path.join(path);
        let Some(baseline) = snapshot.version() else {
            return Ok(WorkspaceWrite::Stale(resolved));
        };
        let (parent, name) = self
            .parent_and_name(path, None)?
            .ok_or_else(|| scope_error("expected a workspace file path"))?;
        match read_snapshot(&parent, name, limit) {
            Ok(current) if current.version().as_ref() == Some(&baseline) => {}
            Ok(_) => return Ok(WorkspaceWrite::Stale(resolved)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(WorkspaceWrite::Stale(resolved));
            }
            Err(error) => return Err(error),
        }
        check_cancelled(cancel)?;
        parent.remove_file(name)?;
        Ok(WorkspaceWrite::Written {
            path: resolved,
            bytes_written: 0,
        })
    }

    /// Remove a regular file without reading its content, for a file past the
    /// read limit (upstream's V4A Delete needs no content). The entry must
    /// still match the stamp taken at open.
    pub fn remove_unread(
        &self,
        path: &Path,
        cancel: &CancellationToken,
    ) -> io::Result<WorkspaceWrite> {
        check_cancelled(cancel)?;
        let resolved = self.path.join(path);
        let (parent, name) = self
            .parent_and_name(path, None)?
            .ok_or_else(|| scope_error("expected a workspace file path"))?;
        let file = open_regular(&parent, name)?;
        let opened = FileStamp::from_metadata(&file.metadata()?);
        let current = parent
            .symlink_metadata(name)
            .ok()
            .and_then(|metadata| FileStamp::from_metadata(&metadata));
        if opened.is_none() || opened != current {
            return Ok(WorkspaceWrite::Stale(resolved));
        }
        check_cancelled(cancel)?;
        parent.remove_file(name)?;
        Ok(WorkspaceWrite::Written {
            path: resolved,
            bytes_written: 0,
        })
    }

    /// Move a regular file that still matches the read snapshot to a free
    /// destination. The destination is claimed with an atomic hard link, so an
    /// existing entry is never replaced, then the source entry is removed.
    pub fn move_snapshot(
        &self,
        from: &Path,
        snapshot: &FileSnapshot,
        to: &Path,
        limit: u64,
        cancel: &CancellationToken,
    ) -> io::Result<WorkspaceWrite> {
        check_cancelled(cancel)?;
        let resolved = self.path.join(to);
        let Some(baseline) = snapshot.version() else {
            return Ok(WorkspaceWrite::Stale(self.path.join(from)));
        };
        let (source_parent, source_name) = self
            .parent_and_name(from, None)?
            .ok_or_else(|| scope_error("expected a workspace file path"))?;
        let (target_parent, target_name) = self
            .parent_and_name(to, None)?
            .ok_or_else(|| scope_error("expected a workspace file path"))?;
        match read_snapshot(&source_parent, source_name, limit) {
            Ok(current) if current.version().as_ref() == Some(&baseline) => {}
            Ok(_) => return Ok(WorkspaceWrite::Stale(self.path.join(from))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(WorkspaceWrite::Stale(self.path.join(from)));
            }
            Err(error) => return Err(error),
        }
        check_cancelled(cancel)?;
        match source_parent.hard_link(source_name, &target_parent, target_name) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "destination already exists — move would overwrite",
                ));
            }
            Err(error) => return Err(error),
        }
        if let Err(error) = source_parent.remove_file(source_name) {
            let _ = target_parent.remove_file(target_name);
            return Err(error);
        }
        Ok(WorkspaceWrite::Written {
            path: resolved,
            bytes_written: 0,
        })
    }

    pub fn replace_snapshot(
        &self,
        path: &Path,
        snapshot: &FileSnapshot,
        bytes: &[u8],
        limit: u64,
        cancel: &CancellationToken,
    ) -> io::Result<WorkspaceWrite> {
        check_cancelled(cancel)?;
        let Some(baseline) = snapshot.version() else {
            return Ok(WorkspaceWrite::Stale(self.path.join(path)));
        };
        let (parent, name) = self
            .parent_and_name(path, None)?
            .ok_or_else(|| scope_error("expected a workspace file path"))?;
        let stamp = FileStamp::from_metadata(&parent.symlink_metadata(name)?);
        if stamp != Some(baseline.stamp) {
            return Ok(WorkspaceWrite::Stale(self.path.join(path)));
        }
        let record_baseline = self
            .reads
            .lock()
            .ok()
            .is_some_and(|reads| reads.baseline(path) == Some(&baseline));
        let bytes = preserve_text_layout(&snapshot.bytes, bytes);
        self.publish(
            Publication {
                path,
                parent,
                name,
                bytes: bytes.as_ref(),
                existing: Some((baseline, snapshot.permissions.clone())),
                record_baseline,
            },
            limit,
            cancel,
        )
    }

    fn publish(
        &self,
        publication: Publication<'_>,
        limit: u64,
        cancel: &CancellationToken,
    ) -> io::Result<WorkspaceWrite> {
        let Publication {
            path,
            parent,
            name,
            bytes,
            existing,
            record_baseline,
        } = publication;
        let resolved = self.path.join(path);
        if bytes.len() as u64 > limit {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                "preserving the file layout would exceed the workspace file size limit",
            ));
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
        let _lock = if existing.is_some() {
            Some(lock_replacements(&staging)?)
        } else {
            None
        };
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
        if let Some((_, permissions)) = &existing {
            #[cfg(unix)]
            let permissions = {
                use cap_std::fs::PermissionsExt;
                cap_std::fs::Permissions::from_mode(permissions.mode() & 0o777)
            };
            staged.set_permissions(permissions.clone())?;
        }
        staged.sync_all()?;
        staged.rewind()?;
        let mut verified = Vec::with_capacity(bytes.len());
        (&mut staged)
            .take(bytes.len() as u64 + 1)
            .read_to_end(&mut verified)?;
        if verified != bytes {
            return Err(io::Error::other("staged file failed verification"));
        }
        let staged_stamp = FileStamp::from_metadata(&staged.metadata()?);
        drop(staged);

        if let Some((baseline, _)) = existing {
            let current = read_snapshot(&parent, name, limit);
            match current {
                Ok(current) if current.version().as_ref() == Some(&baseline) => {}
                Ok(_) => return Ok(WorkspaceWrite::Stale(resolved)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Ok(WorkspaceWrite::Stale(resolved));
                }
                Err(error) => return Err(error),
            }
            check_cancelled(cancel)?;
            temp.rename("contents", &parent, name)?;
        } else {
            check_cancelled(cancel)?;
            temp.hard_link("contents", &parent, name)?;
        }
        drop(temp);
        if let Ok(modified) = parent
            .symlink_metadata(name)
            .and_then(|metadata| metadata.modified())
            && let Ok(mut reads) = self.reads.lock()
        {
            reads.note_seen(path, modified.into_std(), false);
        }
        if record_baseline
            && let Some(stamp) = staged_stamp
            && parent
                .symlink_metadata(name)
                .ok()
                .and_then(|metadata| FileStamp::from_metadata(&metadata))
                == Some(stamp)
            && let Ok(mut reads) = self.reads.lock()
        {
            reads.record(
                path,
                FileVersion {
                    stamp,
                    digest: Sha256::digest(bytes).into(),
                },
                0..0,
                0,
            );
        }
        Ok(WorkspaceWrite::Written {
            path: resolved,
            bytes_written: bytes.len(),
        })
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
                    if let Some(cancel) = create_missing {
                        check_cancelled(cancel)?;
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

fn preserve_text_layout<'a>(original: &[u8], candidate: &'a [u8]) -> Cow<'a, [u8]> {
    const UTF8_BOM: &[u8] = b"\xef\xbb\xbf";
    let add_bom = original.starts_with(UTF8_BOM) && !candidate.starts_with(UTF8_BOM);
    let preserve_crlf = original[..original.len().min(4096)]
        .windows(2)
        .any(|ending| ending == b"\r\n");
    if !add_bom && !preserve_crlf {
        return Cow::Borrowed(candidate);
    }
    let mut normalized =
        Vec::with_capacity(candidate.len() + usize::from(add_bom) * UTF8_BOM.len());
    if add_bom {
        normalized.extend_from_slice(UTF8_BOM);
    }
    if !preserve_crlf {
        normalized.extend_from_slice(candidate);
        return Cow::Owned(normalized);
    }
    let mut remaining = candidate;
    while let Some(index) = remaining
        .iter()
        .position(|byte| matches!(byte, b'\r' | b'\n'))
    {
        normalized.extend_from_slice(&remaining[..index]);
        normalized.extend_from_slice(b"\r\n");
        remaining = &remaining[index
            + if remaining[index..].starts_with(b"\r\n") {
                2
            } else {
                1
            }..];
    }
    normalized.extend_from_slice(remaining);
    Cow::Owned(normalized)
}

pub fn read_regular(directory: &Dir, name: &OsStr, limit: u64) -> io::Result<Vec<u8>> {
    let file = open_regular(directory, name)?;
    let metadata = file.metadata()?;
    read_regular_bytes(file, &metadata, limit)
}

fn open_regular(directory: &Dir, name: &OsStr) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    #[cfg(unix)]
    options.nonblock(true);
    directory.open_with(name, &options)
}

fn read_snapshot(directory: &Dir, name: &OsStr, limit: u64) -> io::Result<FileSnapshot> {
    let mut file = open_regular(directory, name)?;
    let before = file.metadata()?;
    let bytes = read_regular_bytes(&mut file, &before, limit)?;
    let stamp = FileStamp::from_metadata(&before).filter(|before| {
        file.metadata()
            .ok()
            .and_then(|after| FileStamp::from_metadata(&after))
            .as_ref()
            == Some(before)
            && directory
                .symlink_metadata(name)
                .ok()
                .and_then(|after| FileStamp::from_metadata(&after))
                .as_ref()
                == Some(before)
    });
    Ok(FileSnapshot {
        bytes,
        stamp,
        permissions: before.permissions(),
    })
}

fn check_cancelled(cancel: &CancellationToken) -> io::Result<()> {
    if cancel.is_cancelled() {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "file write cancelled",
        ))
    } else {
        Ok(())
    }
}

fn lock_replacements(staging: &Dir) -> io::Result<fs::File> {
    let mut options = OpenOptions::new();
    options
        .read(true)
        .write(true)
        .create(true)
        .follow(FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.mode(0o600).nonblock(true);
    }
    let file = staging.open_with("replace-lock", &options)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.nlink() != 1 {
        return Err(scope_error("expected an unlinked workspace write lock"));
    }
    let file = file.into_std();
    file.try_lock()?;
    Ok(file)
}

fn read_regular_bytes(file: impl Read, metadata: &Metadata, limit: u64) -> io::Result<Vec<u8>> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacement_rejects_changed_bytes_and_preserves_the_current_file() {
        let temporary = tempfile::tempdir().unwrap();
        let project = temporary.path().join("project");
        fs::create_dir(&project).unwrap();
        let target = Path::new("document.txt");
        let path = project.join(target);
        fs::write(&path, "before").unwrap();
        let workspace = Workspace::open(&project, &temporary.path().join("state")).unwrap();
        let WorkspaceRead::File(snapshot) = workspace.read(target, 128).unwrap() else {
            panic!("expected a regular file");
        };
        workspace.record_read(target, snapshot.version().unwrap(), 0..1, 1);

        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&path, "edited").unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        let cancel = CancellationToken::new();
        let outcome = workspace
            .write_file(target, b"replacement", 128, &cancel)
            .unwrap();
        assert!(matches!(outcome, WorkspaceWrite::Stale(_)));
        assert_eq!(fs::read(&path).unwrap(), b"edited");
        assert!(!project.join(STAGING).exists());
    }

    #[test]
    fn only_one_writer_can_replace_the_same_read_version() {
        let temporary = tempfile::tempdir().unwrap();
        let project = temporary.path().join("project");
        let state = temporary.path().join("state");
        fs::create_dir(&project).unwrap();
        let target = Path::new("document.txt");
        fs::write(project.join(target), "original").unwrap();
        let synchronize = std::sync::Barrier::new(2);
        let replaced = std::thread::scope(|scope| {
            let project = &project;
            let state = &state;
            let synchronize = &synchronize;
            let writers = [b"change one", b"change two"].map(|content| {
                scope.spawn(move || {
                    let workspace = Workspace::open(project, state).unwrap();
                    let WorkspaceRead::File(snapshot) = workspace.read(target, 128).unwrap() else {
                        panic!("expected a regular file");
                    };
                    workspace.record_read(target, snapshot.version().unwrap(), 0..1, 1);
                    synchronize.wait();
                    workspace.write_file(target, content, 128, &CancellationToken::new())
                })
            });
            writers.map(|writer| writer.join().unwrap())
        });
        let successes = replaced
            .iter()
            .filter(|result| matches!(result, Ok(WorkspaceWrite::Written { .. })))
            .count();
        assert_eq!(successes, 1);
        assert!(matches!(
            fs::read(project.join(target)).unwrap().as_slice(),
            b"change one" | b"change two"
        ));
    }

    fn stale_fixture() -> (tempfile::TempDir, Workspace, PathBuf) {
        let temporary = tempfile::tempdir().unwrap();
        let project = temporary.path().join("project");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("a.txt"), "one\ntwo\n").unwrap();
        let workspace = Workspace::open(&project, &temporary.path().join("state")).unwrap();
        (temporary, workspace, project)
    }

    fn read_fully(workspace: &Workspace, target: &Path) {
        let WorkspaceRead::File(snapshot) = workspace.read(target, 128).unwrap() else {
            panic!("expected a regular file");
        };
        workspace.record_read(target, snapshot.version().unwrap(), 0..2, 2);
    }

    #[test]
    fn stale_warning_is_silent_for_fresh_and_never_read_files() {
        let (_temporary, workspace, _project) = stale_fixture();
        let target = Path::new("a.txt");
        assert_eq!(workspace.stale_warning(target), None);
        read_fully(&workspace, target);
        assert_eq!(workspace.stale_warning(target), None);
    }

    #[test]
    fn stale_warning_reports_an_external_edit_after_a_read() {
        let (_temporary, workspace, project) = stale_fixture();
        let target = Path::new("a.txt");
        read_fully(&workspace, target);
        let path = project.join(target);
        fs::write(&path, "changed\n").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(later)
            .unwrap();
        let warning = workspace.stale_warning(target).unwrap();
        assert!(warning.ends_with(
            "was modified since you last read it on disk (external edit or unrecorded writer). Re-read the file before writing."
        ));
        assert!(warning.contains("a.txt was modified"));
    }

    #[test]
    fn stale_warning_reports_partial_reads_and_a_write_refreshes_the_stamp() {
        let (_temporary, workspace, _project) = stale_fixture();
        let target = Path::new("a.txt");
        let WorkspaceRead::File(snapshot) = workspace.read(target, 128).unwrap() else {
            panic!("expected a regular file");
        };
        workspace.record_read(target, snapshot.version().unwrap(), 0..1, 2);
        assert!(
            workspace
                .stale_warning(target)
                .unwrap()
                .contains("partial view")
        );
        read_fully(&workspace, target);
        workspace
            .write_file(target, b"new\n", 128, &CancellationToken::new())
            .unwrap();
        assert_eq!(workspace.stale_warning(target), None);
    }
}

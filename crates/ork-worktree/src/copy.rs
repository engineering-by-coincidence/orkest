//! Inspecting source files and copying them into a linked worktree without overwriting anything.

use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Read};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rustix::fs::{CWD, RenameFlags, renameat_with};
use rustix::io::Errno;

static TEMP_CALLS: AtomicU64 = AtomicU64::new(0);

pub(crate) struct Targets<'a> {
    pub(crate) main: &'a Path,
    pub(crate) worktree: &'a Path,
    /// The worktree's own Git directory, where unfinished copies stay out of the working tree.
    pub(crate) git_dir: &'a Path,
}

pub(crate) enum CopyOutcome {
    Copied(u64),
    Skipped,
    TooLarge,
}

/// True for a relative path inside a worktree that never steps up, resets to root, or enters `.git`.
pub(crate) fn is_safe_relative(path: &str) -> bool {
    let mut parts = Path::new(path).components();
    let is_normal = |part: Component<'_>| matches!(part, Component::Normal(name) if name != ".git");
    parts.next().is_some_and(is_normal) && parts.all(is_normal)
}

/// The byte size of `relative` in `main` when it and every directory above it are real, non-link
/// entries and the file itself is a regular file.
pub(crate) fn source_size(main: &Path, relative: &str) -> io::Result<Option<u64>> {
    let mut current = main.to_path_buf();
    let mut parts = Path::new(relative).components().peekable();
    while let Some(part) = parts.next() {
        current.push(part);
        let is_last = parts.peek().is_none();
        let metadata = match fs::symlink_metadata(&current) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        if is_last {
            return Ok(metadata.file_type().is_file().then_some(metadata.len()));
        }
        if !metadata.file_type().is_dir() {
            return Ok(None);
        }
    }
    Ok(None)
}

/// True when nothing exists at `relative` in `worktree` yet, and no directory on the way there is a
/// file or a link that leads outside `worktree`.
pub(crate) fn destination_needed(worktree: &Path, relative: &str) -> io::Result<bool> {
    let mut current = worktree.to_path_buf();
    let mut parts = Path::new(relative).components().peekable();
    while let Some(part) = parts.next() {
        current.push(part);
        let is_last = parts.peek().is_none();
        let metadata = match fs::symlink_metadata(&current) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(true),
            other => other?,
        };
        if is_last {
            return Ok(false);
        }
        if !stays_in_worktree(worktree, &current, &metadata) {
            return Ok(false);
        }
    }
    Ok(false)
}

/// Copies one regular file into `worktree` at mode 0600, creating missing directories at mode 0700.
pub(crate) fn copy_one(
    targets: &Targets<'_>,
    relative: &str,
    max_bytes: u64,
) -> io::Result<CopyOutcome> {
    let Some(file_name) = Path::new(relative).file_name() else {
        return Ok(CopyOutcome::Skipped);
    };
    let Some(source) = open_regular_source(targets.main, relative)? else {
        return Ok(CopyOutcome::Skipped);
    };
    if source.metadata()?.len() > max_bytes {
        return Ok(CopyOutcome::TooLarge);
    }
    let stage_dev = fs::metadata(targets.git_dir)?.dev();
    let Some(parent) = ensure_parent(targets.worktree, relative, stage_dev)? else {
        return Ok(CopyOutcome::Skipped);
    };
    let destination = parent.join(file_name);
    if fs::symlink_metadata(&destination).is_ok() {
        return Ok(CopyOutcome::Skipped);
    }
    let (mut temp_file, temp_path) = create_temp(targets.git_dir)?;
    let written = write_bounded(source, &mut temp_file, max_bytes);
    drop(temp_file);
    let outcome = match written {
        Ok(Some(bytes)) => rename_into_place(&temp_path, &destination, bytes),
        Ok(None) => Ok(CopyOutcome::TooLarge),
        Err(error) => Err(error),
    };
    let _ = fs::remove_file(&temp_path);
    outcome
}

fn open_regular_source(main: &Path, relative: &str) -> io::Result<Option<File>> {
    if source_size(main, relative)?.is_none() {
        return Ok(None);
    }
    let path = main.join(relative);
    let Ok(before) = fs::symlink_metadata(&path) else {
        return Ok(None);
    };
    if !before.file_type().is_file() {
        return Ok(None);
    }
    let file = match File::open(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    let opened = file.metadata()?;
    let same_inode = (before.dev(), before.ino()) == (opened.dev(), opened.ino());
    Ok((opened.file_type().is_file() && same_inode).then_some(file))
}

fn ensure_parent(worktree: &Path, relative: &str, stage_dev: u64) -> io::Result<Option<PathBuf>> {
    let mut current = worktree.to_path_buf();
    if fs::metadata(&current)?.dev() != stage_dev {
        return Err(other_filesystem());
    }
    for part in Path::new(relative)
        .parent()
        .into_iter()
        .flat_map(Path::components)
    {
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if stays_in_worktree(worktree, &current, &metadata) => {}
            Ok(_) => return Ok(None),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if !create_dir_private(worktree, &current)? {
                    return Ok(None);
                }
            }
            Err(error) => return Err(error),
        }
        if fs::metadata(&current)?.dev() != stage_dev {
            return Err(other_filesystem());
        }
    }
    Ok(Some(current))
}

fn create_dir_private(worktree: &Path, directory: &Path) -> io::Result<bool> {
    match DirBuilder::new().mode(0o700).create(directory) {
        Ok(()) => {
            fs::set_permissions(directory, Permissions::from_mode(0o700))?;
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let metadata = fs::symlink_metadata(directory)?;
            Ok(stays_in_worktree(worktree, directory, &metadata))
        }
        Err(error) => Err(error),
    }
}

fn stays_in_worktree(worktree: &Path, directory: &Path, metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_dir()
        || (metadata.file_type().is_symlink()
            && fs::canonicalize(directory)
                .is_ok_and(|real| real.is_dir() && real.starts_with(worktree)))
}

fn create_temp(stage_dir: &Path) -> io::Result<(File, PathBuf)> {
    let pid = std::process::id();
    for _ in 0..64 {
        let call = TEMP_CALLS.fetch_add(1, Ordering::Relaxed);
        let path = stage_dir.join(format!(".ork-{pid}-{call}.tmp"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(file) => {
                file.set_permissions(Permissions::from_mode(0o600))?;
                return Ok((file, path));
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not pick a free temporary file name",
    ))
}

fn write_bounded(source: File, temp: &mut File, max_bytes: u64) -> io::Result<Option<u64>> {
    let limit = max_bytes.saturating_add(1);
    let mut reader = source.take(limit);
    let written = io::copy(&mut reader, temp)?;
    if written > max_bytes {
        return Ok(None);
    }
    temp.sync_all()?;
    Ok(Some(written))
}

fn rename_into_place(temp: &Path, destination: &Path, bytes: u64) -> io::Result<CopyOutcome> {
    match renameat_with(CWD, temp, CWD, destination, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(CopyOutcome::Copied(bytes)),
        Err(Errno::EXIST) => Ok(CopyOutcome::Skipped),
        Err(Errno::XDEV) => Err(other_filesystem()),
        Err(Errno::NOSYS | Errno::NOTSUP | Errno::INVAL) => {
            match fs::hard_link(temp, destination) {
                Ok(()) => Ok(CopyOutcome::Copied(bytes)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(CopyOutcome::Skipped),
                Err(e) if e.kind() == io::ErrorKind::CrossesDevices => Err(other_filesystem()),
                Err(e) => Err(e),
            }
        }
        Err(errno) => Err(io::Error::from(errno)),
    }
}

fn other_filesystem() -> io::Error {
    io::Error::new(io::ErrorKind::CrossesDevices, "on another file system")
}

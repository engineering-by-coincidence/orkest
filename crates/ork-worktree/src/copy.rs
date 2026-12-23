//! Inspecting source files and copying them into a linked worktree without overwriting anything.

use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Read};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_CALLS: AtomicU64 = AtomicU64::new(0);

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
    main: &Path,
    worktree: &Path,
    relative: &str,
    max_bytes: u64,
) -> io::Result<CopyOutcome> {
    let Some(file_name) = Path::new(relative).file_name() else {
        return Ok(CopyOutcome::Skipped);
    };
    let Some(source) = open_regular_source(main, relative)? else {
        return Ok(CopyOutcome::Skipped);
    };
    if source.metadata()?.len() > max_bytes {
        return Ok(CopyOutcome::TooLarge);
    }
    let Some(parent) = ensure_parent(worktree, relative)? else {
        return Ok(CopyOutcome::Skipped);
    };
    let destination = parent.join(file_name);
    if fs::symlink_metadata(&destination).is_ok() {
        return Ok(CopyOutcome::Skipped);
    }
    let (mut temp_file, temp_path) = create_temp(&parent)?;
    let written = write_bounded(source, &mut temp_file, max_bytes);
    drop(temp_file);
    let outcome = match written {
        Ok(Some(bytes)) => link_into_place(&temp_path, &destination, bytes),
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
    let before = match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other?,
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

fn ensure_parent(worktree: &Path, relative: &str) -> io::Result<Option<PathBuf>> {
    let mut current = worktree.to_path_buf();
    let Some(parent) = Path::new(relative).parent() else {
        return Ok(Some(current));
    };
    for part in parent.components() {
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
    if metadata.file_type().is_dir() {
        return true;
    }
    if metadata.file_type().is_symlink() {
        return fs::canonicalize(directory)
            .is_ok_and(|real| real.is_dir() && real.starts_with(worktree));
    }
    false
}

fn create_temp(parent: &Path) -> io::Result<(File, PathBuf)> {
    let pid = std::process::id();
    for _ in 0..64 {
        let call = TEMP_CALLS.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!(".ork-{pid}-{call}.tmp"));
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

fn link_into_place(temp: &Path, destination: &Path, bytes: u64) -> io::Result<CopyOutcome> {
    match fs::hard_link(temp, destination) {
        Ok(()) => Ok(CopyOutcome::Copied(bytes)),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(CopyOutcome::Skipped),
        Err(error) => Err(error),
    }
}

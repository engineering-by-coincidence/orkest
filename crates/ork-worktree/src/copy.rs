//! Inspecting source files and copying them into a linked worktree without overwriting anything.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rustix::fd::AsFd;
use rustix::fs::{
    AtFlags, CWD, Mode, OFlags, RenameFlags, fchmod, linkat, mkdirat, openat, renameat_with, statat,
};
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
    let Some(parent_dir) = ensure_parent(targets.worktree, relative, stage_dev)? else {
        return Ok(CopyOutcome::Skipped);
    };
    copy_into_dir(source, targets.git_dir, &parent_dir, file_name, max_bytes)
}

pub(crate) fn copy_into_dir(
    source: File,
    git_dir: &Path,
    parent_dir: &File,
    file_name: &OsStr,
    max_bytes: u64,
) -> io::Result<CopyOutcome> {
    if statat(parent_dir, file_name, AtFlags::SYMLINK_NOFOLLOW).is_ok() {
        return Ok(CopyOutcome::Skipped);
    }
    let (mut temp_file, temp_path) = create_temp(git_dir)?;
    let written = write_bounded(source, &mut temp_file, max_bytes);
    drop(temp_file);
    let outcome = match written {
        Ok(Some(bytes)) => place_in_dir(&temp_path, parent_dir, file_name, bytes),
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

pub(crate) fn ensure_parent(
    worktree: &Path,
    relative: &str,
    stage_dev: u64,
) -> io::Result<Option<File>> {
    let checked = fs::symlink_metadata(worktree)?;
    if !checked.file_type().is_dir() {
        return Ok(None);
    }
    let Some(mut dir) = open_same_dir(CWD, worktree, &checked, stage_dev)? else {
        return Ok(None);
    };
    let mut current = worktree.to_path_buf();
    for part in Path::new(relative)
        .parent()
        .into_iter()
        .flat_map(Path::components)
    {
        current.push(part);
        let name = Path::new(part.as_os_str());
        let Some(next) = step_dir(&dir, worktree, &current, name, stage_dev)? else {
            return Ok(None);
        };
        dir = next;
    }
    Ok(Some(dir))
}

fn step_dir(
    parent: &File,
    worktree: &Path,
    current: &Path,
    name: &Path,
    stage_dev: u64,
) -> io::Result<Option<File>> {
    match fs::symlink_metadata(current) {
        Ok(meta) if meta.file_type().is_dir() => open_same_dir(parent, name, &meta, stage_dev),
        Ok(meta) if meta.file_type().is_symlink() => open_symlink_dir(worktree, current, stage_dev),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            create_dir_in(parent, worktree, current, name, stage_dev)
        }
        Err(error) => Err(error),
    }
}

fn open_symlink_dir(worktree: &Path, current: &Path, stage_dev: u64) -> io::Result<Option<File>> {
    let Ok(real) = fs::canonicalize(current) else {
        return Ok(None);
    };
    if !real.starts_with(worktree) {
        return Ok(None);
    }
    let meta = fs::symlink_metadata(&real)?;
    if !meta.file_type().is_dir() {
        return Ok(None);
    }
    open_same_dir(CWD, &real, &meta, stage_dev)
}

fn create_dir_in(
    parent: &File,
    worktree: &Path,
    current: &Path,
    name: &Path,
    stage_dev: u64,
) -> io::Result<Option<File>> {
    let private = Mode::RUSR | Mode::WUSR | Mode::XUSR;
    match mkdirat(parent, name, private) {
        Ok(()) => {
            let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW;
            let file = File::from(openat(parent, name, flags, Mode::empty())?);
            fchmod(&file, private)?;
            if file.metadata()?.dev() != stage_dev {
                return Err(other_filesystem());
            }
            Ok(Some(file))
        }
        Err(Errno::EXIST) => step_dir(parent, worktree, current, name, stage_dev),
        Err(errno) => Err(io::Error::from(errno)),
    }
}

fn open_same_dir(
    base: impl AsFd,
    entry: &Path,
    checked: &fs::Metadata,
    stage_dev: u64,
) -> io::Result<Option<File>> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW;
    let file = match openat(base, entry, flags, Mode::empty()) {
        Ok(fd) => File::from(fd),
        Err(Errno::LOOP | Errno::NOTDIR | Errno::NOENT) => return Ok(None),
        Err(errno) => return Err(io::Error::from(errno)),
    };
    let opened = file.metadata()?;
    let same = (opened.dev(), opened.ino()) == (checked.dev(), checked.ino());
    if !opened.file_type().is_dir() || !same {
        return Ok(None);
    }
    if opened.dev() != stage_dev {
        return Err(other_filesystem());
    }
    Ok(Some(file))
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

fn place_in_dir(
    temp: &Path,
    parent_dir: &File,
    file_name: &OsStr,
    bytes: u64,
) -> io::Result<CopyOutcome> {
    match renameat_with(CWD, temp, parent_dir, file_name, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(CopyOutcome::Copied(bytes)),
        Err(Errno::EXIST) => Ok(CopyOutcome::Skipped),
        Err(Errno::XDEV) => Err(other_filesystem()),
        Err(Errno::NOSYS | Errno::NOTSUP | Errno::INVAL) => {
            match linkat(CWD, temp, parent_dir, file_name, AtFlags::empty()) {
                Ok(()) => Ok(CopyOutcome::Copied(bytes)),
                Err(Errno::EXIST) => Ok(CopyOutcome::Skipped),
                Err(Errno::XDEV) => Err(other_filesystem()),
                Err(errno) => Err(io::Error::from(errno)),
            }
        }
        Err(errno) => Err(io::Error::from(errno)),
    }
}

fn other_filesystem() -> io::Error {
    io::Error::new(io::ErrorKind::CrossesDevices, "on another file system")
}

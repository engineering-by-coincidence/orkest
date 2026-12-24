//! Changing a JSON file that belongs to another program.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::{fmt, process};

use serde_json::Value;

/// How often to start again when the other program writes the file at the same time.
const ATTEMPTS: usize = 5;

/// Only the user can read a new file, as with the ones the harnesses write.
const PRIVATE: u32 = 0o600;

/// A configuration file that could not be read or changed. It is as it was.
#[derive(Debug)]
pub struct FileError {
    path: PathBuf,
    problem: Problem,
}

#[derive(Debug)]
enum Problem {
    Access(io::Error),
    Json(serde_json::Error),
    Shape,
    Busy,
}

impl fmt::Display for FileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: ", self.path.display())?;
        match &self.problem {
            Problem::Access(error) => error.fmt(formatter),
            Problem::Json(error) => write!(formatter, "not valid JSON: {error}"),
            Problem::Shape => write!(formatter, "it is not in the form that the harness reads"),
            Problem::Busy => write!(formatter, "another program keeps changing it"),
        }
    }
}

impl std::error::Error for FileError {}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        Self::Access(error)
    }
}

impl From<serde_json::Error> for Problem {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

/// True when the edit would change what the file holds.
pub(crate) fn would_change(
    path: &Path,
    edit: impl Fn(&str) -> serde_json::Result<String>,
) -> Result<bool, FileError> {
    read(path)
        .map_err(Problem::from)
        .and_then(|text| edited(&text, edit))
        .map(|after| after.is_some())
        .map_err(|problem| in_file(path, problem))
}

/// Edits the text of a file. Returns whether that changed what it holds. If not, or if the edit
/// fails, the file is left alone.
pub(crate) fn change(
    path: &Path,
    edit: impl Fn(&str) -> serde_json::Result<String>,
) -> Result<bool, FileError> {
    // The file may be a link into a directory where the user keeps such files. A link that leads
    // nowhere is an error: the user expects a file there.
    let target = if path.is_symlink() {
        fs::canonicalize(path).map_err(|error| in_file(path, error.into()))?
    } else {
        path.to_path_buf()
    };
    let attempt = || -> Result<Option<bool>, Problem> {
        let before = read(&target)?;
        let Some(after) = edited(&before, &edit)? else {
            return Ok(Some(false));
        };
        Ok(replace(&target, &before, &after)?.then_some(true))
    };
    for _ in 0..ATTEMPTS {
        if let Some(changed) = attempt().map_err(|problem| in_file(path, problem))? {
            return Ok(changed);
        }
    }
    Err(in_file(path, Problem::Busy))
}

fn in_file(path: &Path, problem: Problem) -> FileError {
    FileError {
        path: path.to_path_buf(),
        problem,
    }
}

pub(crate) fn access_error(path: &Path, error: io::Error) -> FileError {
    in_file(path, Problem::Access(error))
}

/// The text of a file. One that does not exist has none.
pub(crate) fn read(path: &Path) -> io::Result<String> {
    match fs::read_to_string(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        result => result,
    }
}

/// The text after an edit, or nothing when it would hold the same as before.
fn edited(
    before: &str,
    edit: impl Fn(&str) -> serde_json::Result<String>,
) -> Result<Option<String>, Problem> {
    let is_empty = before.trim().is_empty();
    let before = if is_empty { "{}\n" } else { before };
    let old: Value = serde_json::from_str(before)?;
    let mut after = edit(before).map_err(|_| Problem::Shape)?;
    let new: Value = serde_json::from_str(&after).map_err(|_| Problem::Shape)?;
    if before.ends_with('\n') {
        after.push('\n');
    }
    Ok((new != old).then_some(after))
}

/// Swaps the file for a new one in one step. Returns false when it has changed since it was read.
/// Only a change within the few microseconds between that last look and the swap can be lost.
fn replace(path: &Path, before: &str, after: &str) -> io::Result<bool> {
    let mut permissions = fs::Permissions::from_mode(PRIVATE);
    if path.exists() {
        // A new file could take the place of one that nobody may write.
        permissions = OpenOptions::new()
            .write(true)
            .open(path)?
            .metadata()?
            .permissions();
    }
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".ork-{}", process::id()));
    let new = path.with_file_name(name);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(PRIVATE)
        .open(&new)?;
    let mut swap = || {
        file.write_all(after.as_bytes())?;
        file.set_permissions(permissions.clone())?;
        file.sync_all()?;
        let is_current = read(path)? == before;
        if is_current {
            fs::rename(&new, path)?;
        }
        Ok(is_current)
    };
    let swapped = swap();
    if !matches!(swapped, Ok(true)) {
        let _ = fs::remove_file(&new);
    }
    swapped
}

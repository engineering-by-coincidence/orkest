//! Whether a session is still open or in the middle of a turn, as far as the operating system knows.

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};

use rustix::io::Errno;
use rustix::process::{Pid, test_kill_process};
use serde::{Deserialize, Serialize};

/// Where a harness writes `<pid>-*.json` while a turn runs.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TurnMarker {
    pub directory: PathBuf,
    pub pid: u32,
}

/// True while a program holds a lock on the file. Nothing if the file cannot be opened, which is
/// so in a sandbox that hides it.
pub(crate) fn is_locked(path: &Path) -> Option<bool> {
    let file = File::open(path).ok()?;
    // A lock that is free is taken by this, and given back when the file closes right after.
    Some(matches!(
        file.try_lock_shared(),
        Err(TryLockError::WouldBlock)
    ))
}

/// True while a turn marker `<pid>-*.json` exists in `marker.directory`. Nothing when the
/// directory cannot be read, as in a sandbox that hides it.
pub(crate) fn has_turn_marker(marker: &TurnMarker) -> Option<bool> {
    let entries = fs::read_dir(&marker.directory).ok()?;
    let prefix = format!("{}-", marker.pid);
    for entry in entries {
        let name = entry.ok()?.file_name();
        let matches = name.to_str().is_some_and(|name| {
            name.starts_with(&prefix)
                && Path::new(name)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        });
        if matches {
            return Some(true);
        }
    }
    Some(false)
}

/// True while there is a process with this id.
pub(crate) fn exists(process: u32) -> bool {
    let process = i32::try_from(process).ok().and_then(Pid::from_raw);
    // One that may not be signalled, because it is another user's or outside a sandbox, exists.
    process.is_some_and(|process| test_kill_process(process) != Err(Errno::SRCH))
}

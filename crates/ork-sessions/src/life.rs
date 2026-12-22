//! Whether a session is still open, as far as the operating system knows.

use std::fs::{File, TryLockError};
use std::path::Path;

use rustix::io::Errno;
use rustix::process::{Pid, test_kill_process};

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

/// True while there is a process with this id.
pub(crate) fn exists(process: u32) -> bool {
    let process = i32::try_from(process).ok().and_then(Pid::from_raw);
    // One that may not be signalled, because it is another user's or outside a sandbox, exists.
    process.is_some_and(|process| test_kill_process(process) != Err(Errno::SRCH))
}

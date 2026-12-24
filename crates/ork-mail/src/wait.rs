//! A per-mailbox lock held by `ork mail wait` while a background job waits to wake its session.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::handover::is_file_at;
use crate::{ATTEMPTS, Mail, write_in};

const WAIT: &str = "wait";

/// Holds the wait lock on a mailbox until dropped.
pub struct WaitLock(
    #[expect(
        dead_code,
        reason = "kept open only so the OS holds the file lock until dropped"
    )]
    File,
);

enum Attempt {
    Locked(WaitLock),
    Busy,
    Replaced,
}

impl Mail {
    /// Locks the wait file of `mailbox`, or returns `Ok(None)` when another `wait` already holds it.
    pub fn try_wait(&self, mailbox: &str) -> io::Result<Option<WaitLock>> {
        let dir = self.directory.join(mailbox);
        let path = dir.join(WAIT);
        write_in(&dir, || lock_wait(&path))
    }

    /// True while an `ork mail wait` process holds the wait lock on `mailbox`.
    pub fn is_waiting(&self, mailbox: &str) -> bool {
        let path = self.directory.join(mailbox).join(WAIT);
        let Ok(file) = File::open(path) else {
            return false;
        };
        matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock))
    }
}

fn lock_wait(path: &Path) -> io::Result<Option<WaitLock>> {
    for _ in 0..ATTEMPTS {
        match lock_once(path)? {
            Attempt::Locked(guard) => return Ok(Some(guard)),
            Attempt::Busy => return Ok(None),
            Attempt::Replaced => {}
        }
    }
    Err(ork_home::at(
        path,
        &io::Error::from(io::ErrorKind::WouldBlock),
    ))
}

fn lock_once(path: &Path) -> io::Result<Attempt> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(path)
        .map_err(|err| ork_home::at(path, &err))?;
    match file.try_lock() {
        Ok(()) if is_file_at(&file, path) => Ok(Attempt::Locked(WaitLock(file))),
        Ok(()) => Ok(Attempt::Replaced),
        Err(TryLockError::WouldBlock) => Ok(Attempt::Busy),
        Err(TryLockError::Error(err)) => Err(ork_home::at(path, &err)),
    }
}

/// Removes an unlocked wait file so an empty or handed-over mailbox directory can be removed.
pub(crate) fn clear_wait(mailbox: &Path) {
    let path = mailbox.join(WAIT);
    let Ok(file) = File::open(&path) else {
        return;
    };
    if file.try_lock().is_ok() && is_file_at(&file, &path) {
        let _ = fs::remove_file(&path);
    }
}

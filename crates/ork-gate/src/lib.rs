//! One heavy command at a time, across every session on the machine.
//!
//! The gate is a lock on one file. The operating system releases it when its holder exits, so a
//! crash cannot leave the gate shut.

mod kind;
mod logs;
mod run;
mod shell;
mod tools;

use std::fs::{DirBuilder, File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use crate::kind::{Kind, heavy, kind};
pub use crate::logs::Log;
pub use crate::run::{Streams, run};

/// The gate of one ork home.
pub struct Gate {
    directory: PathBuf,
}

/// Who is inside the gate, for those who wait.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Holder {
    pub pid: u32,
    pub command: String,
    pub directory: PathBuf,
}

/// The right to run a heavy command. It ends when this value is dropped or the process exits.
pub struct Turn {
    lock: File,
}

impl Gate {
    pub fn new(home: &Path) -> Self {
        Self {
            directory: home.join("gate"),
        }
    }

    /// Creates the lock file. A command in a sandbox may not be able to, and can still use it.
    pub fn prepare(&self) -> io::Result<()> {
        self.open().map(drop)
    }

    /// Waits until nobody else is inside, then enters. Calls `waiting` once if there is a wait,
    /// with the current holder when it is known.
    pub fn enter(&self, holder: &Holder, waiting: impl FnOnce(Option<Holder>)) -> io::Result<Turn> {
        let mut lock = self.open()?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                waiting(read(&mut lock));
                lock.lock()?;
            }
            Err(TryLockError::Error(error)) => return Err(error),
        }
        // The turn does not depend on this. Without it, those who wait see no name.
        let _ = sign(&mut lock, holder);
        Ok(Turn { lock })
    }

    /// Opens the lock file, which it creates if need be. A sandbox that forbids both still lets
    /// the file be read, and that is enough to lock it.
    fn open(&self) -> io::Result<File> {
        let path = self.directory.join("lock");
        // Without the directory, opening the file fails and says why.
        let _ = create_private(&self.directory);
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .or_else(|refused| File::open(&path).map_err(|_| refused))
            .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))
    }

    /// A new file for the output of one run. The oldest ones are removed.
    pub fn log(&self) -> io::Result<Log> {
        let directory = self.directory.join("logs");
        create_private(&directory)?;
        Log::create(&directory)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        // The next holder writes its own entry; this only keeps a stale one from being shown.
        let _ = self.lock.set_len(0);
    }
}

/// Command lines and their output can hold secrets, so only the user may read them.
fn create_private(directory: &Path) -> io::Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(directory)
}

fn sign(lock: &mut File, holder: &Holder) -> io::Result<()> {
    lock.set_len(0)?;
    lock.rewind()?;
    lock.write_all(&serde_json::to_vec(holder)?)
}

fn read(lock: &mut File) -> Option<Holder> {
    let mut text = String::new();
    lock.read_to_string(&mut text).ok()?;
    serde_json::from_str(&text).ok()
}

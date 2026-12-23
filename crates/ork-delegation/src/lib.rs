//! Work that a session hands to the CLI of another vendor, with a record of what ran.
//!
//! Each run has a directory with a number. Whoever runs it holds a lock on a file in there, and the
//! operating system gives that back when the process ends. So a run without an end whose lock is free
//! was stopped from outside.

mod work;

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Instant;

use ork_home::{at, create_private, replace};
use serde::{Deserialize, Serialize};

/// Set for a worker, and for everything it starts. It holds the number of the run.
pub const VARIABLE: &str = "ORK_RUN";

/// How many runs are kept.
const KEPT: usize = 100;

/// The files of a run: what is known about it, what the worker was told, what it reported, what its
/// CLI complained about, and its answer.
const RECORD: &str = "record.json";
const PROMPT: &str = "prompt.md";
const LOG: &str = "log.txt";
const COMPLAINTS: &str = "stderr.txt";
const ANSWER: &str = "answer.md";

/// Whoever runs it holds this one.
const LOCK: &str = "lock";

/// The runs of one ork home.
pub struct Runs {
    directory: PathBuf,
}

/// Who is to work, where, and for whom.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Order {
    pub harness: String,
    pub model: String,
    pub effort: Option<String>,
    pub directory: PathBuf,
    /// The home that a variable names. Without one the harness uses the usual home.
    pub home: Option<PathBuf>,
    /// Whose account it is: the home with the login, or the variable that the harness prefers.
    pub account: String,
    /// The session that wants this, by its name.
    pub caller: Option<String>,
    /// The run that this one goes on with.
    pub after: Option<u32>,
    /// What the harness calls the session of the worker, once it has said so.
    pub session: Option<String>,
}

/// What is known about a run.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Record {
    pub id: u32,
    #[serde(flatten)]
    pub order: Order,
    /// When it began, in seconds since 1970.
    pub started: u64,
    /// How long it took, once it has ended.
    pub seconds: Option<u64>,
    /// Why there is no answer, once it has ended without one.
    pub failure: Option<String>,
}

/// A run that is going on. When this is gone, everyone else sees that it is not.
pub struct Run {
    pub record: Record,
    directory: PathBuf,
    begun: Instant,
    _lock: File,
}

impl Runs {
    pub fn new(home: &Path) -> Self {
        Self {
            directory: home.join("runs"),
        }
    }

    /// Begins a run, at a time in seconds since 1970, with what the worker will be told.
    pub fn begin(&self, order: Order, prompt: &str, now: u64) -> io::Result<Run> {
        create_private(&self.directory).map_err(|error| at(&self.directory, &error))?;
        self.prune();
        let mut id = self.ids().into_iter().max().unwrap_or(0) + 1;
        let directory = loop {
            let directory = self.path(id);
            match fs::create_dir(&directory) {
                // Another run began at the same time.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => id += 1,
                Err(error) => return Err(at(&directory, &error)),
                Ok(()) => break directory,
            }
        };
        let lock = File::create(directory.join(LOCK))?;
        lock.lock()?;
        fs::write(directory.join(PROMPT), prompt)?;
        let run = Run {
            record: Record {
                id,
                order,
                started: now,
                seconds: None,
                failure: None,
            },
            directory,
            begun: Instant::now(),
            _lock: lock,
        };
        run.save()?;
        Ok(run)
    }

    /// What is known about a run, if it is still kept.
    pub fn find(&self, id: u32) -> io::Result<Option<Record>> {
        let path = self.path(id).join(RECORD);
        match fs::read(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(at(&path, &error)),
            Ok(text) => Ok(Some(serde_json::from_slice(&text)?)),
        }
    }

    fn path(&self, id: u32) -> PathBuf {
        self.directory.join(id.to_string())
    }

    fn ids(&self) -> Vec<u32> {
        let entries = fs::read_dir(&self.directory).into_iter().flatten();
        let ids = entries.filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok());
        ids.collect()
    }

    /// Drops the oldest runs to make room for one, but none that is going on.
    fn prune(&self) {
        let mut ids = self.ids();
        ids.sort_unstable();
        let excess = (ids.len() + 1).saturating_sub(KEPT);
        for directory in ids.into_iter().take(excess).map(|id| self.path(id)) {
            if !is_going_on(&directory) {
                // What cannot be removed now is tried again next time.
                let _ = fs::remove_dir_all(directory);
            }
        }
    }
}

impl Run {
    /// The file that keeps the answer.
    pub fn answer(&self) -> PathBuf {
        self.directory.join(ANSWER)
    }

    fn save(&self) -> io::Result<()> {
        let record = serde_json::to_vec_pretty(&self.record)?;
        replace(&self.directory.join(RECORD), &record)
    }
}

fn is_going_on(directory: &Path) -> bool {
    let lock = File::open(directory.join(LOCK));
    // A lock that is free is taken by this, and given back at once.
    lock.is_ok_and(|lock| matches!(lock.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

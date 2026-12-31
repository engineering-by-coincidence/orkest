//! Work that a session hands to the CLI of another vendor, with a record of what ran.
//!
//! Each run has a directory with a number. Whoever runs it holds a lock on a file in there, and the
//! operating system gives that back when the process ends. So a run without an end whose lock is free
//! was stopped from outside.

mod credits;
mod events;
mod look;
mod pane;
mod policy;
mod story;
mod turn_watch;
mod work;

use std::error::Error;
use std::fs::{self, File, TryLockError};
use std::ops::Not;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{fmt, io};

use ork_home::{at, create_private, replace};
use serde::{Deserialize, Serialize};

pub use crate::credits::verify_codex_log;
pub use crate::look::{Seen, Steered, Watch};
pub use crate::pane::Said;
pub use crate::policy::{Extras, Policy, Refusal, is_host};
pub use crate::story::{
    Event, Job, Live, Mark, Note, Overview, Point, Row, Standing, State, Step, Story, What,
};
pub use crate::turn_watch::{Change, Doing, Ending, Notice, Sight, TurnWatch};

/// Set for a worker, and for everything it starts. It holds the number of the run.
pub const VARIABLE: &str = "ORK_RUN";

/// How many runs are kept.
const KEPT: usize = 100;

/// The files of a run: what is known about it, what the worker was told, what it reported, what its
/// CLI complained about, and its answer.
const RECORD: &str = "record.json";
const PROMPT: &str = "prompt.md";
const LOG: &str = "log.txt";
/// The same with the kind of each event, one JSON object on a line. The gate adds to it as well.
const EVENTS: &str = "events.jsonl";
const COMPLAINTS: &str = "stderr.txt";
const ANSWER: &str = "answer.md";

/// What someone wants to tell the worker while it works, and its name once the supervisor claims it.
const ADDITION: &str = "addition.md";
const TAKEN: &str = "addition.taken";

/// Whoever runs it holds this one. There is another one beside the runs, for whoever begins one.
const LOCK: &str = "lock";

/// How often to look whether something has changed.
const PAUSE: Duration = Duration::from_millis(100);

/// The runs of one ork home.
pub struct Runs {
    directory: PathBuf,
}

/// What a run is for.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// An answer. The worker can only read.
    Consult,
    /// A task. The worker can write.
    Run,
}

/// Who is to work, where, and for whom.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Order {
    pub kind: Kind,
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
    /// Whether a consultation may look things up on the web.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub web: bool,
    /// Whether the agent works in a pane that its user sees, in a session that goes on after this.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub pane: bool,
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
    /// The terminal of an agent that works in a pane.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal: Option<String>,
}

/// A run that is going on. When this is gone, everyone else sees that it is not.
pub struct Run {
    pub record: Record,
    directory: PathBuf,
    begun: Instant,
    log: File,
    events: File,
    credits_watch: Option<credits::CreditsWatch>,
    rename_failed: bool,
    lock: File,
}

/// Why something could not be done with a run.
#[derive(Debug)]
pub enum RunError {
    /// It never was, or is not kept any more.
    Unknown(u32),
    /// It ended before there was a session.
    NoConversation(u32),
    /// This one is in the same session now, and two at a time would not hear each other.
    GoesOn(u32),
    /// Another task works in this worktree right now.
    SameWorktree(u32, PathBuf),
    /// It was on one account, and would go on with another one.
    OtherAccount(u32, String, String),
    /// It is too late to tell the worker something.
    HasEnded(u32),
    /// The worker never took the addition, or ended before resuming with it.
    NotDelivered(u32),
    /// It failed before the worker could go on with what it was told.
    Failed(u32, String),
    Look(io::Error),
    Start(io::Error),
    Tell(io::Error),
}

impl fmt::Display for RunError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(id) => write!(formatter, "there is no run {id}, or not any more"),
            Self::NoConversation(id) => write!(
                formatter,
                "run {id} ended before there was a conversation to go on with"
            ),
            Self::GoesOn(id) => write!(formatter, "run {id} goes on with that at the moment"),
            Self::SameWorktree(id, worktree) => {
                write!(
                    formatter,
                    "run {id} works in {} at the moment",
                    worktree.display()
                )
            }
            Self::OtherAccount(id, before, now) => write!(
                formatter,
                "run {id} was on the account of {before}, and would go on with that of {now}"
            ),
            Self::HasEnded(id) => write!(formatter, "run {id} has ended"),
            Self::NotDelivered(id) => {
                write!(formatter, "run {id} did not take it; it was not delivered")
            }
            Self::Failed(id, reason) => write!(formatter, "run {id} failed: {reason}"),
            Self::Look(error) => write!(formatter, "could not look it up: {error}"),
            Self::Start(error) => write!(formatter, "could not start it: {error}"),
            Self::Tell(error) => write!(formatter, "could not pass it on: {error}"),
        }
    }
}

impl Error for RunError {}

impl Runs {
    pub fn new(home: &Path) -> Self {
        Self {
            directory: home.join("runs"),
        }
    }

    /// Begins a run, at a time in seconds since 1970. The oldest ones make room for it, but not one whose
    /// session is open.
    pub fn begin(
        &self,
        order: Order,
        now: u64,
        worktree_of: impl Fn(&Path) -> PathBuf,
        is_open: impl Fn(&Record) -> bool,
    ) -> Result<Run, RunError> {
        let turn = create_private(&self.directory).and_then(|()| hold(&self.directory));
        let _turn = turn.map_err(|error| RunError::Start(at(&self.directory, &error)))?;
        let is_in_it = |it: &Record| order.session.is_some() && it.order.session == order.session;
        if let Some(other) = self.going_on().into_iter().find(is_in_it) {
            return Err(RunError::GoesOn(other.id));
        }
        if order.kind == Kind::Run
            && let Some((id, worktree)) = self.active_in_worktree(&order.directory, worktree_of)
        {
            return Err(RunError::SameWorktree(id, worktree));
        }
        self.prune(is_open);
        let run = self.create(order, now);
        run.map_err(RunError::Start)
    }

    /// The task that works in the same worktree around `directory` right now, with that worktree's
    /// real root.
    pub fn active_in_worktree(
        &self,
        directory: &Path,
        worktree_of: impl Fn(&Path) -> PathBuf,
    ) -> Option<(u32, PathBuf)> {
        let worktree = worktree_of(directory);
        let active = self.going_on().into_iter().find(|it| {
            it.order.kind == Kind::Run && worktree_of(&it.order.directory) == worktree
        })?;
        Some((active.id, worktree))
    }

    /// What a worker is asked that goes on with a run, in the same session.
    pub fn resume(&self, id: u32) -> Result<Order, RunError> {
        let order = self.find(id)?.order;
        match order.session {
            Some(_) => Ok(Order {
                after: Some(id),
                ..order
            }),
            None if is_going_on(&self.path(id)) => Err(RunError::GoesOn(id)),
            None => Err(RunError::NoConversation(id)),
        }
    }

    fn create(&self, order: Order, now: u64) -> io::Result<Run> {
        let id = self.ids().into_iter().max().unwrap_or(0).saturating_add(1);
        let directory = self.path(id);
        fs::create_dir(&directory).map_err(|error| at(&directory, &error))?;
        let lock = hold(&directory)?;
        let run = Run {
            record: Record {
                id,
                order,
                started: now,
                seconds: None,
                failure: None,
                terminal: None,
            },
            log: File::create(directory.join(LOG))?,
            events: events::create(&directory)?,
            directory,
            begun: Instant::now(),
            credits_watch: None,
            rename_failed: false,
            lock,
        };
        run.save()?;
        Ok(run)
    }

    /// What is known about a run.
    pub fn find(&self, id: u32) -> Result<Record, RunError> {
        let path = self.path(id).join(RECORD);
        let text = fs::read(&path).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => RunError::Unknown(id),
            _ => RunError::Look(at(&path, &error)),
        })?;
        serde_json::from_slice(&text).map_err(|error| RunError::Look(at(&path, &error.into())))
    }

    /// The answer of a run, if it has given one.
    pub fn answer(&self, id: u32) -> Option<String> {
        fs::read_to_string(self.path(id).join(ANSWER)).ok()
    }

    /// What the worker of a run was told first, if it got that far.
    pub fn prompt(&self, id: u32) -> Option<String> {
        fs::read_to_string(self.path(id).join(PROMPT)).ok()
    }

    /// How a run stands. Whoever has its record may have read that before the run ended.
    pub fn standing(&self, record: &Record) -> Standing {
        match (&record.failure, record.seconds) {
            (Some(reason), _) => Standing::Failed(reason.clone()),
            (None, Some(_)) => Standing::Answered,
            (None, None) if is_going_on(&self.path(record.id)) => Standing::GoesOn,
            (None, None) => Standing::Stopped,
        }
    }

    /// The runs that are going on, the oldest first.
    pub fn going_on(&self) -> Vec<Record> {
        let mut ids = self.ids();
        ids.sort_unstable();
        let ids = ids.into_iter().filter(|id| is_going_on(&self.path(*id)));
        // One without a record has only just begun.
        ids.filter_map(|id| self.find(id).ok()).collect()
    }

    fn path(&self, id: u32) -> PathBuf {
        self.directory.join(id.to_string())
    }

    fn ids(&self) -> Vec<u32> {
        let entries = fs::read_dir(&self.directory).into_iter().flatten();
        let ids = entries.filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok());
        ids.collect()
    }

    /// Drops the oldest runs to make room for one, but none that is going on or can go on in its pane.
    fn prune(&self, is_open: impl Fn(&Record) -> bool) {
        let mut ids = self.ids();
        ids.sort_unstable();
        let excess = (ids.len() + 1).saturating_sub(KEPT);
        for id in ids.into_iter().take(excess) {
            let directory = self.path(id);
            let is_wanted = |it: Record| it.order.pane && is_open(&it);
            if !is_going_on(&directory) && !self.find(id).is_ok_and(is_wanted) {
                // What cannot be removed now is tried again next time.
                let _ = fs::remove_dir_all(directory);
            }
        }
    }
}

impl Run {
    /// Stops this run when Codex's session rollout log shows credit spending, or when the quota
    /// reading lacks recent coverage and the log is unreadable or carries no `rate_limits` lines.
    pub fn stop_on_credits(&mut self, codex_home: &Path, allowance_for: Option<Duration>) {
        let session = self.record.order.session.as_deref();
        let watch = credits::CreditsWatch::new(codex_home, session, allowance_for);
        self.credits_watch = Some(watch);
    }

    /// Saves the prompt that the worker gets.
    pub fn set_prompt(&self, prompt: &str) -> io::Result<()> {
        let path = self.directory.join(PROMPT);
        fs::write(&path, prompt).map_err(|error| at(&path, &error))
    }

    fn save(&self) -> io::Result<()> {
        let record = serde_json::to_vec_pretty(&self.record)?;
        replace(&self.directory.join(RECORD), &record)
    }
}

/// The real path of a directory. A file is an error, like a path that leads nowhere.
pub fn real_directory(path: &Path) -> io::Result<PathBuf> {
    let real = fs::canonicalize(path)?;
    if real.is_dir() {
        Ok(real)
    } else {
        Err(io::ErrorKind::NotADirectory.into())
    }
}

/// Takes the lock in a directory, when nobody else has it.
fn hold(directory: &Path) -> io::Result<File> {
    let lock = File::create(directory.join(LOCK))?;
    lock.lock()?;
    Ok(lock)
}

fn is_going_on(directory: &Path) -> bool {
    let lock = File::open(directory.join(LOCK));
    // A lock that is free is taken by this, and given back at once.
    lock.is_ok_and(|lock| matches!(lock.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

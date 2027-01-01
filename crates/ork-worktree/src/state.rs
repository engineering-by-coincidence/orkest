//! What keeps a linked worktree, and which ones nobody needs any more.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime};

use ork_sessions::LinkedWorktree;
use serde::Serialize;

use crate::git::GitError;
use crate::{judge, place};

/// A worktree that is finished goes when nobody has used it for this long.
pub const IDLE: Duration = Duration::from_hours(3 * 24);

/// Git reads a whole working tree for this, and several at once are still quick.
const AT_ONCE: usize = 4;

/// A linked worktree of a repository.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Worktree {
    pub path: PathBuf,
    /// Nothing if its HEAD is detached.
    pub branch: Option<String>,
    pub head: String,
    /// Seconds since Git last did something in it, such as a commit, a checkout or a change of its index.
    pub idle: u64,
    /// True in a folder for the worktrees of agents. One elsewhere is for its user to remove.
    pub is_for_a_task: bool,
    #[serde(flatten)]
    pub state: State,
}

/// The first thing that keeps a worktree, if there is one.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case", tag = "state")]
pub enum State {
    /// Git still lists it, but there is no checkout of it any more.
    Gone,
    /// Someone has locked it.
    Locked,
    /// A session or a program works there.
    InUse,
    /// It has changes or new files without a commit.
    Changed,
    /// Git was told to overlook changes of files that are there, so nobody knows.
    Overlooked,
    /// A rebase, a merge or the like has stopped halfway. Only Git's record in it can go on.
    Halfway,
    /// It has commits that are on no remote.
    Unpushed {
        commits: u32,
        /// The default branch of the remote has the same change already, after a squash merge.
        is_merged: bool,
    },
    /// A `.env` file of it is not the same in the main worktree, and Git would not bring it back.
    OwnFiles,
    /// Another worktree or repository is in it, where Git does not look.
    Around { other: PathBuf },
    /// Everything in it is committed and on a remote.
    Finished,
    /// Git did not tell.
    Unknown { reason: String },
}

impl Worktree {
    /// True if nothing is lost without it, and nobody has needed it for a while.
    pub fn can_go(&self) -> bool {
        self.is_for_a_task && self.state == State::Finished && self.idle >= IDLE.as_secs()
    }
}

/// What Git keeps about a linked worktree.
#[derive(Default)]
struct Entry {
    path: PathBuf,
    branch: Option<String>,
    head: String,
    is_locked: bool,
}

/// The linked worktrees of the repository with this main worktree, and what keeps each one, given the
/// directories where sessions and programs work.
pub fn list(main: &Path, git: Option<&Path>, busy: &[PathBuf]) -> Result<Vec<Worktree>, String> {
    let entries = entries(main, git).map_err(|error| error.to_string())?;
    let size = entries.len().div_ceil(AT_ONCE).max(1);
    let look = |entry: &Entry| worktree(main, git, busy, entry);
    Ok(thread::scope(|scope| {
        let parts = entries.chunks(size);
        let parts: Vec<_> = parts
            .map(|part| scope.spawn(move || part.iter().map(look).collect::<Vec<_>>()))
            .collect();
        let found = parts.into_iter().filter_map(|part| part.join().ok());
        found.flatten().collect()
    }))
}

fn entries(main: &Path, git: Option<&Path>) -> Result<Vec<Entry>, GitError> {
    let text = judge::ask(git, main, &["worktree", "list", "--porcelain", "-z"])?;
    // The first one is the main worktree.
    let records = text.split("\0\0").skip(1).map(|record| {
        let mut entry = Entry::default();
        for line in record.split('\0') {
            let (name, value) = line.split_once(' ').unwrap_or((line, ""));
            match name {
                "worktree" => {
                    entry.path = fs::canonicalize(value).unwrap_or_else(|_| value.into());
                }
                "HEAD" => value.clone_into(&mut entry.head),
                "branch" => {
                    entry.branch = value.strip_prefix("refs/heads/").map(str::to_owned);
                }
                "locked" => entry.is_locked = true,
                _ => {}
            }
        }
        entry
    });
    Ok(records.filter(|it| it.path.is_absolute()).collect())
}

/// The worktree at a path as it is now, except that it may be in use.
pub(crate) fn at(main: &Path, git: Option<&Path>, path: &Path) -> Option<Worktree> {
    let entries = entries(main, git).ok()?;
    let entry = entries.iter().find(|it| it.path == path)?;
    Some(worktree(main, git, &[], entry))
}

/// True if one of these directories, where sessions and programs work, is in it.
pub(crate) fn is_in_use(path: &Path, busy: &[PathBuf]) -> bool {
    busy.iter().any(|it| it.starts_with(path))
}

fn worktree(main: &Path, git: Option<&Path>, busy: &[PathBuf], entry: &Entry) -> Worktree {
    // Without its own `.git`, Git would speak about the repository around it.
    let checkout = ork_sessions::linked_worktree(&entry.path);
    let checkout = checkout.filter(|it| it.worktree == entry.path);
    let idle = idle(&entry.path, checkout.as_ref());
    let state = match checkout {
        None => State::Gone,
        Some(_) if entry.is_locked => State::Locked,
        Some(_) if is_in_use(&entry.path, busy) => State::InUse,
        Some(checkout) => {
            let state = judge::state(main, git, &checkout, idle >= IDLE.as_secs());
            state.unwrap_or_else(|error| State::Unknown {
                reason: error.to_string(),
            })
        }
    };
    Worktree {
        path: entry.path.clone(),
        branch: entry.branch.clone(),
        head: entry.head.clone(),
        idle,
        is_for_a_task: place::is_for_a_task(main, &entry.path),
        state,
    }
}

/// Seconds since Git last did something there. Its directory is no sign of that, because there are
/// programs that put a file into every worktree.
fn idle(path: &Path, checkout: Option<&LinkedWorktree>) -> u64 {
    let changed = |path: PathBuf| fs::metadata(path).ok()?.modified().ok();
    let times = match checkout {
        Some(it) => [
            changed(it.git_dir.join("HEAD")),
            changed(it.git_dir.join("index")),
            last_entry(&it.git_dir.join("logs/HEAD")),
        ],
        None => [changed(path.to_path_buf()), None, None],
    };
    let newest = times.into_iter().flatten().max();
    let newest = newest.unwrap_or_else(SystemTime::now);
    newest.elapsed().unwrap_or_default().as_secs()
}

/// When Git last wrote a line to this log. A clean-up by Git changes the file as well.
fn last_entry(log: &Path) -> Option<SystemTime> {
    let log = fs::read(log).ok()?;
    let log = String::from_utf8_lossy(&log);
    let (who_and_when, _) = log.lines().next_back()?.split_once('\t')?;
    let seconds = who_and_when.rsplit(' ').nth(1)?.parse().ok()?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(seconds))
}

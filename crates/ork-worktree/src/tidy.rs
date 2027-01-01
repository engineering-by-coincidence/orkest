//! Removing the worktrees that agents have left behind, once a day in each repository.

use std::fs::{self, File};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ork_home::{create_private, replace};
use serde::{Deserialize, Serialize};

use crate::git::{self, GitError};
use crate::state::{Worktree, at, is_in_use, list};

/// Seconds between two times.
const DAY: u64 = 24 * 60 * 60;

/// Seconds for which ork says what it has removed.
const MEMORY: u64 = 30 * DAY;

/// Git deletes the files one by one, and stopping it in the middle would leave half of them.
const PATIENCE: Duration = Duration::from_mins(30);

/// What ork remembers about the worktrees of each repository.
pub struct Worktrees {
    directory: PathBuf,
}

#[derive(Default, Deserialize, Serialize)]
struct Record {
    main: PathBuf,
    /// When someone last tidied up, in seconds since 1970.
    tidied: u64,
    removed: Vec<Removed>,
}

/// A worktree that ork has removed. Its branch is still there. Without a branch, ork keeps the commit
/// for as long as it remembers this.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Removed {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub head: String,
    /// In seconds since 1970.
    pub at: u64,
}

impl Record {
    /// Stops keeping the commit of a worktree, unless another one that is gone had the same.
    fn let_go(&self, main: &Path, git: Option<&Path>, it: &Removed) {
        let has_it = |other: &Removed| other.branch.is_none() && other.head == it.head;
        if !self.removed.iter().any(has_it) {
            let _ = keep(main, git, it, false);
        }
    }
}

impl Worktrees {
    pub fn new(home: &Path) -> Self {
        Self {
            directory: home.join("worktrees"),
        }
    }

    /// True for a repository with linked worktrees where nobody has tidied up today.
    pub fn is_due(&self, main: &Path, now: u64) -> bool {
        let linked = fs::read_dir(main.join(".git/worktrees"));
        linked.is_ok_and(|mut it| it.next().is_some())
            && self.read(main).tidied.saturating_add(DAY) <= now
    }

    /// Removes what can go, if nobody else does that now or did today. `busy` finds the directories
    /// where sessions and programs work. If it cannot tell, everything stays.
    pub fn tidy(
        &self,
        main: &Path,
        git: Option<&Path>,
        busy: impl Fn() -> Option<Vec<PathBuf>>,
        now: u64,
    ) -> io::Result<()> {
        create_private(&self.directory)?;
        let lock = File::create(self.file(main, "lock"))?;
        if lock.try_lock().is_err() || !self.is_due(main, now) {
            return Ok(());
        }
        let Some(at_work) = busy() else {
            return Ok(());
        };
        let found = list(main, git, &at_work).map_err(io::Error::other)?;
        let mut record = self.read(main);
        main.clone_into(&mut record.main);
        record.tidied = now;
        let removed = record.removed.into_iter();
        let (known, old) = removed.partition(|it| it.at.saturating_add(MEMORY) > now);
        record.removed = known;
        self.write(&record)?;
        for it in old {
            record.let_go(main, git, &it);
        }
        for candidate in found.into_iter().filter(Worktree::can_go) {
            // The one before may have taken a while, and someone may have begun to work here.
            let candidate = at(main, git, &candidate.path);
            let Some(candidate) = candidate.filter(Worktree::can_go) else {
                continue;
            };
            // This comes last, because the questions to Git can take long as well.
            if busy().is_none_or(|busy| is_in_use(&candidate.path, &busy)) {
                continue;
            }
            let candidate = Removed {
                path: candidate.path,
                branch: candidate.branch,
                head: candidate.head,
                at: now,
            };
            if remove(main, git, &candidate).is_err() {
                record.let_go(main, git, &candidate);
                continue;
            }
            record.removed.push(candidate);
            self.write(&record)?;
        }
        Ok(())
    }

    /// What ork has removed in a repository during the last weeks, the oldest first.
    pub fn removed(&self, main: &Path) -> Vec<Removed> {
        self.read(main).removed
    }

    /// The main worktrees of the repositories where ork has tidied up. One that is gone is forgotten.
    pub fn repositories(&self) -> Vec<PathBuf> {
        let files = fs::read_dir(&self.directory)
            .into_iter()
            .flatten()
            .flatten();
        let mut found = Vec::new();
        for file in files.map(|it| it.path()) {
            let Some(record) = read(&file) else {
                continue;
            };
            if record.main.is_dir() {
                found.push(record.main);
            } else {
                let _ = fs::remove_file(&file);
                let _ = fs::remove_file(file.with_extension("lock"));
            }
        }
        found.sort();
        found
    }

    fn read(&self, main: &Path) -> Record {
        let record = read(&self.file(main, "json"));
        record.filter(|it| it.main == main).unwrap_or_default()
    }

    fn write(&self, record: &Record) -> io::Result<()> {
        let text = serde_json::to_vec(record)?;
        replace(&self.file(&record.main, "json"), &text)
    }

    /// A file that people can tell from its name, and no other repository has.
    fn file(&self, main: &Path, extension: &str) -> PathBuf {
        let path = main.to_string_lossy();
        let name = path.trim_matches('/');
        let name = name.replace(|letter: char| !letter.is_alphanumeric(), "-");
        let start = name.char_indices().rev().nth(199).map_or(0, |(at, _)| at);
        let name = name.get(start..).unwrap_or_default();
        // FNV-1a, because `/a-b` and `/a_b` have the same name.
        let bytes = main.as_os_str().as_bytes().iter();
        let hash = bytes.fold(0xcbf2_9ce4_8422_2325, |hash: u64, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        });
        self.directory
            .join(format!("{name}-{hash:016x}.{extension}"))
    }
}

fn remove(main: &Path, git: Option<&Path>, it: &Removed) -> Result<(), GitError> {
    let path = it.path.to_str();
    let path = path.ok_or_else(|| GitError::Failed("its path is not UTF-8".to_owned()))?;
    keep(main, git, it, true)?;
    let removal = ["worktree", "remove", "--", path];
    git::text(git, main, &removal, Instant::now() + PATIENCE).map(|_| ())
}

/// Keeps the commit of a worktree without a branch, or no longer. It is on a remote as far as the last
/// `git fetch` tells, but its branch there may be gone since.
fn keep(main: &Path, git: Option<&Path>, it: &Removed, is_kept: bool) -> Result<(), GitError> {
    if it.branch.is_some() {
        return Ok(());
    }
    let reference = format!("refs/ork/removed/{}", it.head);
    let arguments = if is_kept {
        ["update-ref", &reference, &it.head]
    } else {
        ["update-ref", "-d", &reference]
    };
    git::text(git, main, &arguments, Instant::now() + PATIENCE).map(|_| ())
}

fn read(file: &Path) -> Option<Record> {
    let is_record = file.extension().is_some_and(|it| it == "json");
    serde_json::from_slice(&fs::read(file).ok().filter(|_| is_record)?).ok()
}

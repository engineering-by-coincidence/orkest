//! ork worktree: which linked worktrees a repository has, and what keeps each one.

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use ork_delegation::Runs;
use ork_home::Home;
use ork_sessions::Sessions;
use ork_worktree::{FOLDER, IDLE, Removed, State, Worktree, Worktrees};
use rustix::process::{getuid, setsid};
use serde::Serialize;

use crate::age::{age, ago};
use crate::commands::home;
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::table::Table;

#[derive(Serialize)]
pub(crate) struct Report {
    /// Whether to say which repository each one is.
    #[serde(skip)]
    all: bool,
    repositories: Vec<Repository>,
    /// When this was so, in seconds since 1970.
    now: u64,
}

#[derive(Serialize)]
struct Repository {
    /// Its main worktree.
    main: PathBuf,
    worktrees: Vec<Worktree>,
    /// What ork has removed during the last weeks.
    removed: Vec<Removed>,
}

/// The repository around this directory, or every one in which ork has tidied up.
pub(crate) fn run(all: bool, environment: &Environment) -> Result<Report, Error> {
    let home = home(environment)?;
    let store = Worktrees::new(home.root());
    let here = environment.directory.as_deref();
    let here = here.and_then(ork_sessions::main_worktree);
    let mains: BTreeSet<_> = if all {
        store.repositories().into_iter().chain(here).collect()
    } else {
        BTreeSet::from([here.ok_or(Error::NoRepository)?])
    };
    let git = environment.find("git");
    // Where programs work is only needed to remove something. A sandbox hides it.
    let places = [at_work(&home), programs(environment)];
    let busy: Vec<_> = places.into_iter().flatten().flatten().collect();
    let repositories = mains.into_iter().map(|main| {
        let worktrees = ork_worktree::list(&main, git.as_deref(), &busy);
        Ok(Repository {
            worktrees: worktrees.map_err(|error| Error::Look(io::Error::other(error)))?,
            removed: store.removed(&main),
            main,
        })
    });
    Ok(Report {
        all,
        repositories: repositories.collect::<Result<_, Error>>()?,
        now: environment::now().as_secs(),
    })
}

/// Starts to tidy up around a directory where a session begins to work, without waiting for it.
pub(super) fn tidy_later(home: &Home, directory: &Path, environment: &Environment) {
    let Some(main) = ork_sessions::main_worktree(directory) else {
        return;
    };
    let is_due = Worktrees::new(home.root()).is_due(&main, environment::now().as_secs());
    let Some(executable) = environment.executable.as_ref().filter(|_| is_due) else {
        return;
    };
    let _ = Command::new(executable)
        .args(["worktree", "--tidy"])
        .current_dir(main)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Removes what nobody needs any more, in the repository around this directory.
pub(crate) fn tidy(environment: &Environment) -> Result<(), Error> {
    // The session that has started this may end before.
    let _ = setsid();
    let home = home(environment)?;
    let here = environment.directory.as_deref();
    let main = here.and_then(ork_sessions::main_worktree);
    let main = main.ok_or(Error::NoRepository)?;
    let busy = || Some([at_work(&home)?, programs(environment)?].concat());
    let git = environment.find("git");
    let now = environment::now().as_secs();
    Worktrees::new(home.root())
        .tidy(&main, git.as_deref(), busy, now)
        .map_err(Error::Record)
}

/// Where sessions are open, and where workers have a task. Nothing if the records cannot be read.
fn at_work(home: &Home) -> Option<Vec<PathBuf>> {
    let sessions = Sessions::new(home.root()).open(environment::now().as_secs());
    let sessions = sessions.ok()?.into_iter().map(|it| it.worktree);
    let runs = Runs::new(home.root()).going_on().into_iter();
    let places = sessions.chain(runs.map(|it| it.order.directory));
    Some(
        places
            .map(|it| fs::canonicalize(&it).unwrap_or(it))
            .collect(),
    )
}

/// The working directories of the user's programs, such as a shell or a development server. Nothing if
/// the system does not tell, which shows when this program is not among them.
fn programs(environment: &Environment) -> Option<Vec<PathBuf>> {
    let own = fs::canonicalize(environment.directory.as_deref()?).ok()?;
    let found: Vec<_> = if cfg!(target_os = "linux") {
        let processes = fs::read_dir("/proc").ok()?.flatten();
        let links = processes.filter_map(|it| fs::read_link(it.path().join("cwd")).ok());
        links.collect()
    } else {
        let user = getuid().as_raw().to_string();
        let output = Command::new(environment.find("lsof")?)
            .args(["-nP", "-a", "-d", "cwd", "-u", &user, "-Fn"])
            .stdin(Stdio::null())
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        let names = text.lines().filter_map(|line| line.strip_prefix('n'));
        names.map(PathBuf::from).collect()
    };
    found.contains(&own).then_some(found)
}

impl fmt::Display for Report {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.repositories.is_empty() {
            return write!(formatter, "no repository with other worktrees is known yet");
        }
        for (index, repository) in self.repositories.iter().enumerate() {
            if index > 0 {
                write!(formatter, "\n\n")?;
            }
            if self.all {
                writeln!(formatter, "{}", repository.main.display())?;
            }
            self.list(repository, formatter)?;
        }
        Ok(())
    }
}

impl Report {
    fn list(&self, repository: &Repository, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let short = |path: &Path| {
            let below = path.strip_prefix(&repository.main).unwrap_or(path);
            below.display().to_string()
        };
        let named = |branch: &Option<String>, head: &str| {
            let commit = || head.chars().take(9).collect();
            branch.clone().unwrap_or_else(commit)
        };
        let rows = repository.worktrees.iter().map(|it| {
            [
                short(&it.path),
                named(&it.branch, &it.head),
                age(it.idle),
                reason(it),
            ]
        });
        let rows: Vec<_> = rows.collect();
        if rows.is_empty() {
            write!(formatter, "no other worktrees")?;
        } else {
            write!(formatter, "{}", Table(rows))?;
        }
        repository.removed.iter().try_for_each(|it| {
            let when = ago(self.now.saturating_sub(it.at));
            let (path, name) = (short(&it.path), named(&it.branch, &it.head));
            write!(formatter, "\nremoved {when}: {path} ({name})")
        })
    }
}

/// Why a worktree is still there.
fn reason(worktree: &Worktree) -> String {
    match &worktree.state {
        State::Gone => "there is no checkout any more; `git worktree prune` forgets it".to_owned(),
        State::Locked => "locked".to_owned(),
        State::InUse => "in use".to_owned(),
        State::Changed => "has changes without a commit".to_owned(),
        State::Overlooked => "git was told to overlook changes in some of its files".to_owned(),
        State::Halfway => "a rebase, a merge or the like has stopped halfway".to_owned(),
        State::Around { other } => {
            let other = other.strip_prefix(&worktree.path).unwrap_or(other);
            format!("another repository may be in it, at {}", other.display())
        }
        State::Unpushed { commits, is_merged } => {
            let plural = if *commits == 1 { "" } else { "s" };
            let merged = if *is_merged {
                ", but squash-merged"
            } else {
                ""
            };
            format!("{commits} commit{plural} on no remote{merged}")
        }
        State::OwnFiles => "its .env files are not those of the main worktree".to_owned(),
        State::Finished if !worktree.is_for_a_task => {
            format!("finished, but outside of {FOLDER}, so it is yours to remove")
        }
        State::Finished if worktree.can_go() => {
            "finished, and goes with the next clean-up".to_owned()
        }
        State::Finished => format!("finished, and goes when idle for {}", age(IDLE.as_secs())),
        State::Unknown { reason } => format!("git does not tell: {reason}"),
    }
}

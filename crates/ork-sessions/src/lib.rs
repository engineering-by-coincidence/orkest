//! The agent sessions that are open on this machine.
//!
//! Each has a file of its own, which only its hooks write, so nobody has to wait for a lock. What its
//! agent says about it is in another one beside that, and so is what leads to it from outside. A
//! session that is killed leaves its files behind, and the operating system says that it is gone.

mod agents;
mod clear;
mod focus;
mod life;
mod name;
mod note;
mod place;
mod route;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use ork_home::{at, beside, create_private, replace};
use serde::{Deserialize, Serialize};

pub use crate::agents::{Agent, SubAgent, SubAgents};
pub use crate::focus::{FocusError, caption};
use crate::place::Place;

/// Seconds after which a session that nothing was heard of is dropped. Its next event brings it
/// back. This is for the rare one that only seems open, because another program got its process id.
const KEPT: u64 = 7 * 24 * 60 * 60;

/// The files of a session, by their extensions.
pub(crate) const SESSION: &str = "json";
pub(crate) const FOCUS: &str = "focus";
pub(crate) const ROUTE: &str = "route";
pub(crate) const NOTE: &str = "note";
pub(crate) const CLEAR: &str = "clear";
const KINDS: [&str; 5] = [SESSION, FOCUS, ROUTE, NOTE, CLEAR];

/// The root of the worktree around a directory, by its real path. Outside of a repository, the
/// directory itself.
pub fn worktree(directory: &Path) -> PathBuf {
    Place::of(directory).worktree
}

/// The same directory in the main worktree of its repository, for a real path. If there is no such
/// worktree, what all worktrees share. Outside of a repository, the directory itself.
pub fn in_main_worktree(directory: &Path) -> PathBuf {
    Place::of(directory).in_main_worktree(directory)
}

/// The linked worktree around a directory and the main worktree of its repository, when there is
/// both. In the main worktree itself, in a bare repository, in a submodule and outside of a
/// repository this is nothing.
pub fn linked_worktree(directory: &Path) -> Option<(PathBuf, PathBuf)> {
    Place::of(directory).linked_worktree()
}

/// The branch checked out in a worktree, read directly from its Git `HEAD`.
pub fn branch(worktree: &Path) -> Option<String> {
    place::branch(worktree)
}

/// The open sessions of one ork home.
pub struct Sessions {
    directory: PathBuf,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Working,
    /// It waits for its user.
    Idle,
    /// The same, but its user has stopped it, so nobody else should make it go on.
    Interrupted,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Idle => "idle",
            Self::Interrupted => "interrupted",
        }
    }
}

/// An open session.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Session {
    /// What people and agents call it.
    pub name: String,
    pub harness: String,
    /// What its harness calls it.
    pub id: String,
    /// The home of its harness, if that is not the usual one. A second account has one.
    pub home: Option<PathBuf>,
    /// Whose account it uses: the home with its login, or the variable that overrides it.
    pub account: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub directory: PathBuf,
    pub worktree: PathBuf,
    /// What all worktrees of a repository share.
    pub project: PathBuf,
    pub state: State,
    /// When it came into this state, in seconds since 1970.
    pub since: u64,
    /// Its sub-agents that work now.
    pub agents: Vec<Agent>,
    /// Which of its agents have asked its user something and got no answer yet, and when. Its own agent
    /// has the id of the session here, a sub-agent another one.
    pub asking: BTreeMap<String, u64>,
    /// How often in a row its agent was done, if a hook made it go on after each time but the last.
    pub stops: u32,
    /// When its agent began to work for the first time since the session was opened.
    pub started: Option<u64>,
    /// What it is doing, in the words of its agent.
    pub focus: Option<String>,
    /// The process that calls its hooks. Several sessions can share one.
    pub process: u32,
    /// A file that its harness keeps locked while it is open.
    pub lock: Option<PathBuf>,
}

/// What an event says about the effort of a session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effort<'a> {
    Unchanged,
    Default,
    Named(&'a str),
}

/// A session as one of its hooks sees it.
pub struct Sighting<'a> {
    pub harness: &'a str,
    pub id: &'a str,
    pub home: Option<PathBuf>,
    pub account: String,
    pub model: Option<String>,
    pub effort: Effort<'a>,
    pub directory: PathBuf,
    pub state: State,
    pub sub_agents: SubAgents<'a>,
    /// True when its agent has just come to an end.
    pub is_done: bool,
    /// True when the harness has just cleared an earlier session for this one.
    pub is_clear: bool,
    pub process: u32,
    /// A file that its harness may keep locked while it is open.
    pub lock: Option<PathBuf>,
}

/// A session after one of its hooks has seen it.
pub struct Recorded {
    pub session: Session,
    /// True when ork sees this open session for the first time, without an earlier one behind it.
    pub is_new: bool,
    /// True when its agent begins to work for the first time since the session was opened.
    pub has_started: bool,
    /// The key of the session that this one has taken over, if it did.
    pub replaced: Option<String>,
    /// True when the session on file changed.
    pub changed: bool,
}

impl Sessions {
    pub fn new(home: &Path) -> Self {
        Self {
            directory: home.join("sessions"),
        }
    }

    /// Records what a hook sees, at a time in seconds since 1970.
    pub fn record(&self, seen: Sighting<'_>, now: u64) -> io::Result<Recorded> {
        let path = self.path(seen.harness, seen.id);
        // What a session left behind that was killed says nothing about the one that resumes it.
        let before = read(&path).filter(|before| is_open(&path, before, now));
        let predecessor = if before.is_none() && seen.is_clear {
            self.predecessor(&seen, now)?
        } else {
            self.drop_cleared_in_process(seen.harness, seen.id, seen.process);
            None
        };
        let prior = before.as_ref().or(predecessor.as_ref());
        let is_new = prior.is_none();
        let place = Place::of(&seen.directory);
        let stops = before.as_ref().map_or(0, |before| before.stops);
        let started = before.as_ref().and_then(|before| before.started);
        let has_started = started.is_none() && seen.state == State::Working;
        let (agents, asking) = agents::retained(before.as_ref(), &seen);
        let session = Session {
            // It keeps its name when it moves to another project, and when it is cleared.
            name: prior.map_or_else(|| name::of(seen.id, &place.name()), |it| it.name.clone()),
            harness: seen.harness.to_owned(),
            id: seen.id.to_owned(),
            home: seen.home,
            account: seen.account,
            // Not every event has these, and a cleared session runs in the same process.
            model: seen.model.or_else(|| prior.and_then(|it| it.model.clone())),
            effort: match seen.effort {
                Effort::Unchanged => prior.and_then(|it| it.effort.clone()),
                Effort::Default => None,
                Effort::Named(effort) => Some(effort.to_owned()),
            },
            directory: seen.directory,
            worktree: place.worktree,
            project: place.project,
            state: seen.state,
            since: before
                .as_ref()
                .filter(|before| before.state == seen.state)
                .map_or(now, |before| before.since),
            agents,
            asking,
            stops: if seen.is_done {
                stops.saturating_add(1)
            } else {
                0
            },
            started: started.or(has_started.then_some(now)),
            focus: None,
            process: seen.process,
            // A harness that stops using its lock must not make its sessions look closed.
            lock: seen.lock.filter(|lock| life::is_locked(lock) == Some(true)),
        };
        let _ = remove(&path.with_extension(CLEAR));
        let changed = before.as_ref() != Some(&session);
        if changed {
            create_private(&self.directory).map_err(|error| at(&self.directory, &error))?;
            if before.is_none() {
                self.prune(now);
            }
            replace(&path, &serde_json::to_vec(&session)?)?;
        }
        let replaced = match &predecessor {
            Some(old) => {
                self.finish_take_over(old, &session)?;
                Some(old.key())
            }
            None => None,
        };
        Ok(Recorded {
            session,
            is_new,
            has_started,
            replaced,
            changed,
        })
    }

    /// Notes that the session's own agent has asked its user something.
    pub fn asks(
        &self,
        harness: &str,
        id: &str,
        model: Option<&str>,
        effort: Effort<'_>,
        now: u64,
    ) -> io::Result<bool> {
        self.change(harness, id, now, |session| {
            session.note_model(model, effort);
            session.go_on(now);
            session.asking.insert(id.to_owned(), now);
        })
    }

    /// Notes that the session's own agent goes on with its work, so it waits for no answer.
    pub fn goes_on(
        &self,
        harness: &str,
        id: &str,
        model: Option<&str>,
        effort: Effort<'_>,
        now: u64,
    ) -> io::Result<bool> {
        self.change(harness, id, now, |session| {
            session.note_model(model, effort);
            session.go_on(now);
        })
    }

    /// Notes that a hook makes an agent go on that was done.
    pub fn keep_going(&self, harness: &str, id: &str, now: u64) -> io::Result<bool> {
        self.change(harness, id, now, |session| session.work(now))
    }

    /// Changes what is on file about an open session. One that is not there comes with its next prompt.
    pub(crate) fn change(
        &self,
        harness: &str,
        id: &str,
        now: u64,
        change: impl FnOnce(&mut Session),
    ) -> io::Result<bool> {
        let path = self.path(harness, id);
        let Some(before) = read(&path).filter(|before| is_open(&path, before, now)) else {
            return Ok(false);
        };
        let mut session = before.clone();
        change(&mut session);
        if session == before {
            return Ok(false);
        }
        replace(&path, &serde_json::to_vec(&session)?)?;
        Ok(true)
    }

    /// True when a session is open in another process than this one. Two windows can show the same.
    pub fn is_elsewhere(&self, harness: &str, id: &str, process: u32, now: u64) -> bool {
        let session = open(&self.path(harness, id), now);
        session.is_some_and(|session| session.process != process)
    }

    /// Forgets a session that has ended.
    pub fn end(&self, harness: &str, id: &str) -> io::Result<()> {
        let path = self.path(harness, id);
        let mut files = KINDS.iter().map(|kind| path.with_extension(kind));
        files.try_for_each(|file| remove(&file))
    }

    /// Sets what a session is doing, in one line, and returns that. An empty text takes it away.
    pub fn set_focus(&self, session: &Session, text: &str) -> Result<String, FocusError> {
        let text = focus::line(text)?;
        let path = self.path(&session.harness, &session.id);
        let path = path.with_extension(FOCUS);
        if text.is_empty() {
            remove(&path)?;
        } else {
            replace(&path, text.as_bytes())?;
        }
        Ok(text)
    }

    /// One open session, with its current caption if it has set one.
    pub fn get(&self, harness: &str, id: &str, now: u64) -> Option<Session> {
        open(&self.path(harness, id), now)
    }

    /// Every session that is open now. Those in the same worktree follow each other.
    pub fn open(&self, now: u64) -> io::Result<Vec<Session>> {
        let files = self.files(SESSION);
        let files = files.map_err(|error| at(&self.directory, &error))?;
        let mut sessions: Vec<_> = files.iter().filter_map(|path| open(path, now)).collect();
        sessions.sort_by(|a, b| (&a.worktree, &a.name).cmp(&(&b.worktree, &b.name)));
        Ok(sessions)
    }

    /// The open session among these, each a harness and an id, that a command runs in. A harness
    /// that was started from another one passes on that one's id as well. It began later. When its hooks
    /// have not reported it, or the outer one was resumed since, this is the outer one.
    pub fn innermost(&self, ids: &[(&str, &str)], now: u64) -> Option<Session> {
        let paths = ids.iter().map(|(harness, id)| self.path(harness, id));
        let sessions = paths.filter_map(|path| open(&path, now));
        sessions.max_by_key(|session| session.started)
    }

    /// The open session of a harness that runs in this process, or the last one that began to work there.
    pub fn in_process(&self, harness: &str, process: u32, now: u64) -> io::Result<Option<Session>> {
        let sessions = self.open(now)?.into_iter();
        let its = sessions.filter(|it| it.harness == harness && it.process == process);
        Ok(its.max_by_key(|session| session.started))
    }

    /// Removes what the sessions left behind that could not say goodbye.
    fn prune(&self, now: u64) {
        let is_gone = |path: &&PathBuf| open(path, now).is_none();
        let sessions = self.files(SESSION).unwrap_or_default();
        for path in sessions.iter().filter(is_gone) {
            // Its session may be opened again in this moment, and the file is a new one then. Under a
            // name of its own nobody else replaces it, so what is in it now is certain.
            let aside = beside(path);
            let _ = fs::rename(path, &aside);
            if open(&aside, now).is_some() {
                let _ = fs::hard_link(&aside, path);
            }
            let _ = fs::remove_file(aside);
        }
        let others = [FOCUS, ROUTE, NOTE, CLEAR].map(|kind| self.files(kind).unwrap_or_default());
        for path in others.concat() {
            if !path.with_extension(SESSION).exists() {
                let _ = fs::remove_file(path);
            }
        }
    }

    /// The files of one kind.
    pub(crate) fn files(&self, kind: &str) -> io::Result<Vec<PathBuf>> {
        let entries = match fs::read_dir(&self.directory) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries?,
        };
        let paths = entries.flatten().map(|entry| entry.path());
        // The others are about to take the place of one of these.
        let is_whole = |path: &PathBuf| path.extension().is_some_and(|it| it == kind);
        Ok(paths.filter(is_whole).collect())
    }

    pub(crate) fn path(&self, harness: &str, id: &str) -> PathBuf {
        let path = self.directory.join(key(harness, id));
        path.with_extension(SESSION)
    }
}

/// What the files about a session are called. An id can hold anything, and its hash is always good
/// for that.
pub fn key(harness: &str, id: &str) -> String {
    format!("{harness}-{:016x}", name::hash(id))
}

impl Session {
    /// What the files about it are called, and its mailbox.
    pub fn key(&self) -> String {
        key(&self.harness, &self.id)
    }

    /// What it does, in the words of a report, and since when.
    pub fn activity(&self) -> (&'static str, u64) {
        let question = self.asking.values().min();
        question.map_or((self.state.name(), self.since), |since| {
            ("asking its user", *since)
        })
    }

    fn note_model(&mut self, model: Option<&str>, effort: Effort<'_>) {
        if let Some(model) = model {
            self.model = Some(model.to_owned());
        }
        match effort {
            Effort::Unchanged => {}
            Effort::Default => self.effort = None,
            Effort::Named(effort) => self.effort = Some(effort.to_owned()),
        }
    }

    /// Its own agent is at work, and has the answer if it has asked something.
    fn go_on(&mut self, now: u64) {
        self.asking.remove(&self.id);
        self.stops = 0;
        // A hook of someone else can keep an agent going that was done, and no event says so.
        self.work(now);
    }

    /// When its user has stopped its agent, only a prompt makes it work again.
    fn work(&mut self, now: u64) {
        if self.state == State::Idle {
            self.state = State::Working;
            self.since = now;
        }
    }

    /// Its state as a single word for labels: `working`, `idle`, `interrupted` or `asking`.
    pub fn label_state(&self) -> &'static str {
        if self.asking.is_empty() {
            self.state.name()
        } else {
            "asking"
        }
    }

    /// True while its own agent or one of its sub-agents is working.
    pub fn is_busy(&self) -> bool {
        self.state == State::Working || !self.agents.is_empty()
    }

    /// True when it only goes on once its user has answered: its own agent, or one of its sub-agents
    /// while there is nothing else to do.
    pub fn is_asking(&self) -> bool {
        self.asking.contains_key(&self.id) || (self.state == State::Idle && !self.asking.is_empty())
    }
}

pub(crate) fn is_open(path: &Path, session: &Session, now: u64) -> bool {
    // A lock that is held says nothing when the process has ended. The session was opened again then.
    let is_locked = session.lock.as_deref().and_then(life::is_locked);
    now.saturating_sub(session.since) < KEPT
        && clear::is_fresh(path, now)
        && life::exists(session.process)
        && is_locked != Some(false)
}

/// What the hooks of a session have written, whether it is still open or not.
pub(crate) fn read(path: &Path) -> Option<Session> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// An open session, with what its agent says.
fn open(path: &Path, now: u64) -> Option<Session> {
    let session = read(path).filter(|session| is_open(path, session, now))?;
    let focus = fs::read_to_string(path.with_extension(FOCUS)).ok();
    Some(Session { focus, ..session })
}

/// Removes a file that may be gone already.
pub(crate) fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(at(path, &error)),
        _ => Ok(()),
    }
}

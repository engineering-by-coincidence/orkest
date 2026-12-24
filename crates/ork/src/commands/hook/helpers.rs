//! Welcome text, worktree population, and gate preparation for `ork hook`.

use std::path::Path;

use ork_gate::Gate;
use ork_harness::{Effort as EventEffort, Harness};
use ork_sessions::{Effort, Recorded, Session, Sessions, TurnMarker};

use crate::commands::home;
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::texts::{self, Access};

/// What an agent has to know that begins to work.
pub(super) fn welcome(
    own: &Session,
    sessions: &Sessions,
    access: Access<'_>,
) -> Result<Option<String>, Error> {
    let mut others = sessions
        .open(environment::now().as_secs())
        .map_err(Error::Look)?;
    others.retain(|other| other.worktree == own.worktree && other.key() != own.key());
    if !others.is_empty() {
        return Ok(Some(texts::welcome(own, &others, access)));
    }
    // The MCP server asks those that have its tools. The others cannot be woken before they run a
    // command of ork, and this is one.
    Ok(matches!(access, Access::Command(_)).then(|| texts::request(own, access)))
}

pub(super) fn first_files(
    recorded: &Recorded,
    sessions: &Sessions,
    environment: &Environment,
) -> Option<String> {
    if recorded.is_new {
        populate(&recorded.session.directory, environment)
    } else if recorded.has_started {
        sessions.take_note(&recorded.session)
    } else {
        None
    }
}

pub(super) fn populate(directory: &Path, environment: &Environment) -> Option<String> {
    let git = environment.find("git");
    texts::copied_files(&ork_worktree::populate(directory, git.as_deref()))
}

pub(super) fn join<const N: usize>(parts: [Option<String>; N]) -> Option<String> {
    let texts: Vec<String> = parts.into_iter().flatten().collect();
    (!texts.is_empty()).then(|| texts.join("\n\n"))
}

pub(super) fn effort(effort: &EventEffort) -> Effort<'_> {
    match effort {
        EventEffort::Unchanged => Effort::Unchanged,
        EventEffort::Default => Effort::Default,
        EventEffort::Named(level) => Effort::Named(level),
    }
}

/// Where a harness marks that a turn of this session runs. Only Kiro does.
pub(super) fn turn_marker(
    harness: Harness,
    session: &str,
    environment: &Environment,
) -> Option<TurnMarker> {
    let home = environment.places().home(harness)?;
    Some(TurnMarker {
        directory: environment.kiro_turns.clone()?,
        pid: harness.turn_process(&home, session)?,
    })
}

/// The command may need the gate in a sandbox where it cannot create the lock. `ork setup` did, in
/// a directory that people clear now and then. If this fails, the gate itself says so.
pub(super) fn prepare_gate(environment: &Environment) {
    if let Ok(home) = home(environment) {
        let _ = Gate::new(home.root()).prepare();
    }
}

//! ork hook: answer a harness, and note what its session does.

use std::io;
use std::path::Path;

use ork_gate::Gate;
use ork_harness::{Event, Harness, Phase, SessionEvent};
use ork_sessions::{Session, Sessions, Sighting, State};
use serde_json::Value;

use crate::commands::home;
use crate::environment::Environment;
use crate::error::Error;

/// Reads one event from standard input. No answer means that the harness carries on.
pub(crate) fn run(harness: Harness, environment: &Environment) -> Result<Option<Value>, Error> {
    match harness.event(io::stdin().lock()).map_err(Error::Event)? {
        Event::Command(line) => {
            prepare_gate(environment);
            let program = &environment.program;
            let heavy = ork_gate::heavy(&line, program);
            Ok(heavy.map(|command| harness.refusal(&reason(&command, program))))
        }
        Event::Session(event) => {
            let text = record(harness, event, environment)?;
            Ok(text.map(|text| harness.addition(&text)))
        }
        Event::Other => Ok(None),
    }
}

/// Notes what the session does. Returns what its agent has to know, if it is about to read.
fn record(
    harness: Harness,
    event: SessionEvent,
    environment: &Environment,
) -> Result<Option<String>, Error> {
    let sessions = Sessions::new(home(environment)?.root());
    let state = match event.phase {
        Phase::Prompt
        | Phase::Stop {
            has_sub_agent: true,
        } => State::Working,
        Phase::Idle
        | Phase::Stop {
            has_sub_agent: false,
        } => State::Idle,
        Phase::Ended => {
            let ended = sessions.end(harness.name(), &event.id);
            return ended.map(|()| None).map_err(Error::Record);
        }
    };
    let user_home = environment.user_home.as_deref();
    let seen = Sighting {
        harness: harness.name(),
        id: &event.id,
        home: environment.places().other(harness).map(Path::to_path_buf),
        model: event.model,
        directory: event.directory,
        state,
        process: environment.parent,
        lock: user_home.and_then(|user_home| harness.lock(user_home, &event.id)),
    };
    let recorded = sessions.record(seen, environment.now);
    let recorded = recorded.map_err(Error::Record)?;
    if event.phase != Phase::Prompt || !recorded.has_started {
        return Ok(None);
    }
    let own = recorded.session;
    let mut others = sessions.open(environment.now).map_err(Error::Look)?;
    others.retain(|other| other.worktree == own.worktree && other.name != own.name);
    Ok((!others.is_empty()).then(|| neighbours(&own, &others, &environment.program)))
}

/// What a session has to know that starts where others are open.
fn neighbours(own: &Session, others: &[Session], program: &str) -> String {
    let others = others.iter().map(|other| {
        let focus = other.focus.as_ref();
        let focus = focus.map_or_else(String::new, |focus| format!(": {focus}"));
        let state = other.state.name();
        format!("- {} ({}, {state}){focus}\n", other.name, other.harness)
    });
    format!(
        "Other agent sessions are open in this worktree:\n{}This session is called {}. Say in a few \
         words what you do, so that they can see it too: `{program} focus \"...\"`",
        others.collect::<String>(),
        own.name
    )
}

/// The command may need the gate in a sandbox where it cannot create the lock. `ork setup` did, in
/// a directory that people clear now and then. If this fails, the gate itself says so.
fn prepare_gate(environment: &Environment) {
    if let Ok(home) = home(environment) {
        let _ = Gate::new(home.root()).prepare();
    }
}

fn reason(command: &str, program: &str) -> String {
    format!(
        "This is a heavy command, and other agents share this machine. To check a change, test or \
         lint only the files it touches. If you need the whole run, put `{program} gate --` right in \
         front of the command, and it waits for its turn: `{program} gate -- {command}`"
    )
}

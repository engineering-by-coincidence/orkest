//! ork hook: answer a harness, note what its session does, and hand over mail.

use std::io;
use std::path::Path;

use ork_gate::Gate;
use ork_harness::{Event, Harness, Moment, Phase, SessionEvent};
use ork_home::Home;
use ork_mail::{Mail, Message};
use ork_sessions::{Session, Sessions, Sighting, State};
use serde_json::Value;

use crate::commands::{home, mail, note_route};
use crate::environment::{self, Environment};
use crate::error::Error;

/// Reads one event from standard input. No answer means that the harness carries on.
pub(crate) fn run(harness: Harness, environment: &Environment) -> Result<Option<Value>, Error> {
    let program = &environment.program;
    let (moment, text) = match harness.event(io::stdin().lock()).map_err(Error::Event)? {
        Event::Command(command) => {
            prepare_gate(environment);
            if let Some(heavy) = ork_gate::heavy(&command.line, program) {
                return Ok(Some(harness.refusal(&reason(&heavy, program))));
            }
            let letters = command.reader.map(|id| {
                let home = home(environment)?;
                letters(
                    &home,
                    &ork_sessions::key(harness.name(), &id),
                    program,
                    |_| true,
                )
            });
            (Moment::Command, letters.transpose()?.flatten())
        }
        Event::Session(event) => handle(harness, &event, environment)?,
        Event::Other => return Ok(None),
    };
    Ok(text.map(|text| harness.tell(moment, &text)))
}

/// Notes what a session does. Returns what its agent has to know, if it can be told now.
///
/// Mail comes last, because a message that was taken from the mailbox has to be shown.
fn handle(
    harness: Harness,
    event: &SessionEvent,
    environment: &Environment,
) -> Result<(Moment, Option<String>), Error> {
    let home = home(environment)?;
    let program = &environment.program;
    let sessions = Sessions::new(home.root());
    let mailbox = ork_sessions::key(harness.name(), &event.id);
    let user_home = environment.user_home.as_deref();
    let record = |state| {
        let seen = Sighting {
            harness: harness.name(),
            id: &event.id,
            home: environment.places().other(harness).map(Path::to_path_buf),
            model: event.model.clone(),
            directory: event.directory.clone(),
            state,
            process: environment.parent,
            lock: user_home.and_then(|user_home| harness.lock(user_home, &event.id)),
        };
        let recorded = sessions.record(seen, environment::now().as_secs());
        let recorded = recorded.map_err(Error::Record)?;
        note_route(&recorded.session, &sessions, environment);
        Ok(recorded)
    };
    match event.phase {
        Phase::Prompt => {
            let recorded = record(State::Working)?;
            let newcomer = recorded.has_started.then_some(recorded.session);
            let welcome = newcomer.map(|own| welcome(harness, &own, &sessions, program));
            let letters = letters(&home, &mailbox, program, |_| true)?;
            let texts = [welcome.transpose()?.flatten(), letters];
            let texts: Vec<_> = texts.into_iter().flatten().collect();
            let text = (!texts.is_empty()).then(|| texts.join("\n\n"));
            Ok((Moment::Prompt, text))
        }
        Phase::Stop { has_sub_agent } => {
            // It is idle before it looks for mail. A sender does the reverse, so one of the two
            // always notices the other.
            record(if has_sub_agent {
                State::Working
            } else {
                State::Idle
            })?;
            let letters = letters(&home, &mailbox, program, |message| !message.is_quiet)?;
            if letters.is_some() {
                let _ = record(State::Working);
            }
            Ok((Moment::Stop, letters))
        }
        Phase::Idle => record(State::Idle).map(|_| (Moment::Stop, None)),
        Phase::Interrupted => record(State::Interrupted).map(|_| (Moment::Stop, None)),
        Phase::Ended => {
            let ended = sessions.end(harness.name(), &event.id);
            ended.map(|()| (Moment::Stop, None)).map_err(Error::Record)
        }
    }
}

/// The mail that a session reads now.
fn letters(
    home: &Home,
    mailbox: &str,
    program: &str,
    is_wanted: impl Fn(&Message) -> bool,
) -> Result<Option<String>, Error> {
    let messages = Mail::new(home.root()).take(mailbox, is_wanted);
    let messages = messages.map_err(Error::Mailbox)?;
    Ok((!messages.is_empty()).then(|| mail::delivery(&messages, program)))
}

/// What an agent has to know that begins to work where others are.
fn welcome(
    harness: Harness,
    own: &Session,
    sessions: &Sessions,
    program: &str,
) -> Result<Option<String>, Error> {
    let now = environment::now().as_secs();
    let mut others = sessions.open(now).map_err(Error::Look)?;
    others.retain(|other| other.worktree == own.worktree && other.name != own.name);
    let request = format!(
        "This session is called {}. Before anything else, run `{program} focus '...'` with a few \
         words on what you do. Other agents see that, and can reach you.",
        own.name
    );
    if others.is_empty() {
        // Only the commands of its agent know what leads to an Antigravity session. This is one.
        return Ok((harness == Harness::Antigravity).then_some(request));
    }
    let others = others.iter().map(|other| {
        let focus = other.focus.as_ref();
        let focus = focus.map_or_else(String::new, |focus| format!(": {focus}"));
        let state = other.state.name();
        format!("- {} ({}, {state}){focus}\n", other.name, other.harness)
    });
    Ok(Some(format!(
        "Other agent sessions are open in this worktree:\n{}{request} Before you change what one of \
         them works on, ask: `{program} mail send <name> '...'`. An answer reaches you by itself.",
        others.collect::<String>()
    )))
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

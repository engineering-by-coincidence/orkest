//! ork hook: answer a harness, note what its session does, and hand over mail.

use std::io;
use std::path::Path;

use ork_gate::Gate;
use ork_harness::{Command, Effort as EventEffort, Event, Harness, Moment, Phase, SessionEvent};
use ork_home::Home;
use ork_mail::{Mail, Message};
use ork_sessions::{Effort, Recorded, Session, Sessions, Sighting, State, SubAgent, SubAgents};
use serde_json::Value;

use crate::commands::{home, mail, note_route};
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::texts::{self, Access};

/// Reads one event from standard input. No answer means that the harness carries on.
pub(crate) fn run(harness: Harness, environment: &Environment) -> Result<Option<Value>, Error> {
    let program = &environment.program;
    let (moment, text, title) = match harness.event(io::stdin().lock()).map_err(Error::Event)? {
        Event::Command(command) => {
            prepare_gate(environment);
            if let Some(heavy) = ork_gate::heavy(&command.line, program) {
                if !environment.is_worker {
                    let _ = note_command(harness, &command, environment);
                }
                return Ok(Some(harness.refusal(&texts::refusal(&heavy, program))));
            }
            let letters = if environment.is_worker {
                None
            } else {
                on_command(harness, &command, environment)?
            };
            (Moment::Command, letters, None)
        }
        // The agent that has it work is the one to deal with. Nobody else has to know it.
        Event::Session(_) if environment.is_worker => return Ok(None),
        Event::Session(event) => handle(harness, &event, environment)?,
        Event::Other => return Ok(None),
    };
    Ok(harness.answer(moment, text.as_deref(), title.as_deref()))
}

/// Notes that an agent or a sub-agent runs a command, without reading mail.
fn note_command(
    harness: Harness,
    command: &Command,
    environment: &Environment,
) -> Result<(), Error> {
    let Some(event) = &command.session else {
        return Ok(());
    };
    let sessions = Sessions::new(home(environment)?.root());
    let now = environment::now().as_secs();
    if event.agent != event.id {
        return handle_sub_agent(harness, event, &sessions, now);
    }
    sessions
        .goes_on(
            harness.name(),
            &event.id,
            event.model.as_deref(),
            effort(&event.effort),
            now,
        )
        .map_err(Error::Record)
}

/// Notes that an agent goes on with a command, and returns the mail that it reads on the way.
fn on_command(
    harness: Harness,
    command: &Command,
    environment: &Environment,
) -> Result<Option<String>, Error> {
    if let Some(event) = command.session.as_ref().filter(|it| it.agent != it.id) {
        let sessions = Sessions::new(home(environment)?.root());
        let now = environment::now().as_secs();
        handle_sub_agent(harness, event, &sessions, now)?;
        return Ok(None);
    }
    let Some(id) = &command.reader else {
        return Ok(None);
    };
    let program = &environment.program;
    let mailbox = ork_sessions::key(harness.name(), id);
    let home = home(environment)?;
    let now = environment::now().as_secs();
    let model = command
        .session
        .as_ref()
        .and_then(|event| event.model.as_deref());
    let effort = command
        .session
        .as_ref()
        .map_or(Effort::Unchanged, |event| effort(&event.effort));
    let noted = Sessions::new(home.root()).goes_on(harness.name(), id, model, effort, now);
    noted.map_err(Error::Record)?;
    mail::catch_up(&home, &mailbox, environment);
    // It has seen what it is about to mark as read. The next hook has the rest.
    if command.line.contains(&format!("{program} mail ack")) {
        return Ok(None);
    }
    letters(&home, &mailbox, Access::of(harness, program), 0, |_| true)
}

/// Notes what a session does. Returns what its agent has to know, or the title for its session.
///
/// Mail comes last, because a message that was taken from the mailbox has to be shown.
fn handle(
    harness: Harness,
    event: &SessionEvent,
    environment: &Environment,
) -> Result<(Moment, Option<String>, Option<String>), Error> {
    let home = home(environment)?;
    let access = Access::of(harness, &environment.program);
    let sessions = Sessions::new(home.root());
    let (name, id) = (harness.name(), &event.id[..]);
    let mailbox = ork_sessions::key(name, id);
    let now = environment::now().as_secs();
    let nothing = (Moment::Stop, None, None);
    if event.agent != event.id {
        handle_sub_agent(harness, event, &sessions, now)?;
        return Ok(nothing);
    }
    let record = |state| record_session(harness, event, state, &home, &sessions, environment);
    let effort = effort(&event.effort);
    match &event.phase {
        // The user has the same session open in another window, and goes on there.
        Phase::Opened { .. } | Phase::Ended { .. }
            if sessions.is_elsewhere(name, id, environment.parent, now) =>
        {
            Ok(nothing)
        }
        Phase::SubagentStart | Phase::SubagentStop => Ok(nothing),
        Phase::Question => sessions
            .asks(name, id, event.model.as_deref(), effort, now)
            .map(|()| nothing)
            .map_err(Error::Record),
        Phase::Step => sessions
            .goes_on(name, id, event.model.as_deref(), effort, now)
            .map(|()| nothing)
            .map_err(Error::Record),
        Phase::Prompt => {
            let recorded = record(State::Working)?;
            on_prompt(&recorded, &home, &sessions, access, environment)
        }
        Phase::Stop { sub_agents } => {
            let has_sub_agent = sub_agents.as_ref().is_some_and(|it| !it.is_empty());
            // It is idle before it looks for mail. A sender does the reverse, so one of the two
            // always notices the other.
            let recorded = record(if has_sub_agent {
                State::Working
            } else {
                State::Idle
            })?;
            mail::catch_up(&home, &mailbox, environment);
            if !harness.can_keep_going(recorded.session.stops) {
                mail::start_again(&home, &recorded.session, environment)?;
                return Ok(nothing);
            }
            let letters = letters(&home, &mailbox, access, 0, |message| !message.is_quiet)?;
            if letters.is_some() {
                let _ = sessions.keep_going(name, id, now);
            }
            Ok((Moment::Stop, letters, None))
        }
        Phase::Opened { needs_title, .. } => {
            let recorded = record(State::Idle)?;
            if recorded.is_new {
                let files = populate(&recorded.session.directory, environment);
                let _ = sessions.set_note(&recorded.session, files.as_deref());
            }
            let title = needs_title.then_some(recorded.session.name);
            Ok((Moment::Start, None, title))
        }
        Phase::Failed => record(State::Idle).map(|_| nothing),
        Phase::Interrupted => record(State::Interrupted).map(|_| nothing),
        Phase::Ended { is_clear: true } => sessions
            .clear(name, id, now)
            .map(|()| nothing)
            .map_err(Error::Record),
        Phase::Ended { is_clear: false } => sessions
            .end(name, id)
            .map(|()| nothing)
            .map_err(Error::Record),
    }
}

fn record_session(
    harness: Harness,
    event: &SessionEvent,
    state: State,
    home: &Home,
    sessions: &Sessions,
    environment: &Environment,
) -> Result<Recorded, Error> {
    let sub_agents = match &event.phase {
        Phase::Opened { .. } => SubAgents::Clear,
        Phase::Prompt if harness != Harness::ClaudeCode => SubAgents::NewTurn,
        Phase::Stop {
            sub_agents: Some(running),
        } => SubAgents::Retain(running),
        _ => SubAgents::Keep,
    };
    let user_home = environment.user_home.as_deref();
    let seen = Sighting {
        harness: harness.name(),
        id: &event.id,
        home: environment.places().other(harness).map(Path::to_path_buf),
        model: event.model.clone(),
        effort: effort(&event.effort),
        directory: event.directory.clone(),
        state,
        sub_agents,
        is_done: matches!(event.phase, Phase::Stop { .. }),
        is_clear: matches!(event.phase, Phase::Opened { is_clear: true, .. }),
        process: environment.parent,
        lock: user_home.and_then(|user_home| harness.lock(user_home, &event.id)),
    };
    let now = environment::now().as_secs();
    let recorded = sessions.record(seen, now).map_err(Error::Record)?;
    if let Some(previous) = &recorded.replaced {
        Mail::new(home.root())
            .hand_over(previous, &recorded.session.key())
            .map_err(Error::Mailbox)?;
    }
    note_route(&recorded.session, sessions, environment);
    Ok(recorded)
}

fn handle_sub_agent(
    harness: Harness,
    event: &SessionEvent,
    sessions: &Sessions,
    now: u64,
) -> Result<(), Error> {
    let recorded = match &event.phase {
        Phase::SubagentStop
        | Phase::Stop { .. }
        | Phase::Failed
        | Phase::Interrupted
        | Phase::Ended { .. } => {
            sessions.sub_agent_stops(harness.name(), &event.id, &event.agent, now)
        }
        phase => {
            let is_asking = harness == Harness::ClaudeCode && matches!(phase, Phase::Question);
            let agent = SubAgent {
                id: &event.agent,
                kind: event.agent_kind.as_deref(),
                is_asking,
            };
            sessions.sub_agent_works(harness.name(), &event.id, agent, now)
        }
    };
    recorded.map_err(Error::Record)
}

/// The mail that a session reads now, from a hook that says this many bytes besides.
fn letters(
    home: &Home,
    mailbox: &str,
    access: Access<'_>,
    besides: usize,
    is_wanted: impl Fn(&Message) -> bool,
) -> Result<Option<String>, Error> {
    let messages = Mail::new(home.root()).take(mailbox, besides, is_wanted);
    let messages = messages.map_err(Error::Mailbox)?;
    Ok((!messages.is_empty()).then(|| texts::delivery(&messages, access)))
}

/// What an agent has to know that begins to work.
fn welcome(
    own: &Session,
    sessions: &Sessions,
    access: Access<'_>,
) -> Result<Option<String>, Error> {
    let now = environment::now().as_secs();
    let mut others = sessions.open(now).map_err(Error::Look)?;
    others.retain(|other| other.worktree == own.worktree && other.name != own.name);
    if !others.is_empty() {
        return Ok(Some(texts::welcome(own, &others, access)));
    }
    // The MCP server asks those that have its tools. The others cannot be woken before they run a
    // command of ork, and this is one.
    Ok(matches!(access, Access::Command(_)).then(|| texts::request(own, access)))
}

/// Copies missing worktree files on first sighting, or takes the note saved when the session opened.
fn on_prompt(
    recorded: &Recorded,
    home: &Home,
    sessions: &Sessions,
    access: Access<'_>,
    environment: &Environment,
) -> Result<(Moment, Option<String>, Option<String>), Error> {
    let mailbox = recorded.session.key();
    mail::catch_up(home, &mailbox, environment);
    let files = first_files(recorded, sessions, environment);
    let newcomer = recorded.has_started.then_some(&recorded.session);
    let welcome = newcomer
        .map(|own| welcome(own, sessions, access))
        .transpose()?
        .flatten();
    let start = join([files, welcome]);
    let besides = start.as_ref().map_or(0, String::len);
    let letters = letters(home, &mailbox, access, besides, |_| true)?;
    Ok((Moment::Prompt, join([start, letters]), None))
}

fn first_files(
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

fn populate(directory: &Path, environment: &Environment) -> Option<String> {
    let git = environment.find("git");
    texts::copied_files(&ork_worktree::populate(directory, git.as_deref()))
}

fn join<const N: usize>(parts: [Option<String>; N]) -> Option<String> {
    let texts: Vec<String> = parts.into_iter().flatten().collect();
    (!texts.is_empty()).then(|| texts.join("\n\n"))
}

fn effort(effort: &EventEffort) -> Effort<'_> {
    match effort {
        EventEffort::Unchanged => Effort::Unchanged,
        EventEffort::Default => Effort::Default,
        EventEffort::Named(level) => Effort::Named(level),
    }
}
/// The command may need the gate in a sandbox where it cannot create the lock. `ork setup` did, in
/// a directory that people clear now and then. If this fails, the gate itself says so.
fn prepare_gate(environment: &Environment) {
    if let Ok(home) = home(environment) {
        let _ = Gate::new(home.root()).prepare();
    }
}

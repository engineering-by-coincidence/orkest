//! Welcome text, worktree population, and gate preparation for `ork hook`.

use std::path::Path;

use ork_delegation::{Runs, Said};
use ork_gate::Gate;
use ork_harness::{Effort as EventEffort, Harness, Phase, SessionEvent};
use ork_home::Home;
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

/// Notes which session it is that begins to work in a pane for someone, if nobody waited until then. It
/// is shown with its task until it says itself what it does.
pub(super) fn note_session(home: &Home, own: &Session, environment: &Environment) {
    let Some(herdr) = &environment.herdr else {
        return;
    };
    let (harness, id) = (own.harness.as_str(), own.id.as_str());
    let runs = Runs::new(home.root());
    let task = runs.meet(&herdr.terminal, (harness, id));
    let Some(task) = task.and_then(|run| runs.prompt(run)) else {
        return;
    };
    let sessions = Sessions::new(home.root());
    let known = sessions.get(harness, id, environment::now().as_secs());
    if known.is_some_and(|session| session.focus.is_none()) {
        let _ = sessions.set_focus(own, &texts::topic(&task));
    }
}

/// Keeps what an agent says at the end of a turn, or why that has failed, if it works in a pane for
/// someone.
pub(super) fn note_said(
    home: &Home,
    harness: Harness,
    event: &SessionEvent,
    environment: &Environment,
) {
    let is_failure = event.phase == Phase::Failed;
    let text = if is_failure {
        Some(
            event
                .failure
                .as_deref()
                .unwrap_or("its CLI does not say why"),
        )
    } else {
        event.last_message.as_deref()
    };
    let (Some(text), Some(herdr)) = (text, &environment.herdr) else {
        return;
    };
    let said = Said {
        at: environment::now().as_secs(),
        text: text.to_owned(),
        is_failure,
    };
    // Nobody reads what this hook complains about, and the one who waits hears that there is no answer.
    let session = (harness.name(), event.id.as_str());
    let _ = Runs::new(home.root()).note_said(&herdr.terminal, session, &said);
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

pub(super) fn event(
    harness: Harness,
    environment: &Environment,
) -> Result<ork_harness::Event, Error> {
    let places = environment.places();
    let harness_home = places
        .other(harness)
        .map(Path::to_path_buf)
        .or_else(|| places.home(harness));
    let context = ork_harness::EventContext {
        session_id: environment.caller_id(harness),
        home: harness_home.as_deref(),
    };
    harness
        .event(std::io::stdin().lock(), context)
        .map_err(Error::Event)
}

pub(super) fn quiet_notice(environment: &Environment, subagent: bool) -> Option<String> {
    let gate = Gate::new(home(environment).ok()?.root());
    Some(match gate.quiet().ok()?? {
        ork_gate::Quiet::Urgent => {
            "Urgent benchmark. Yield now and end this turn. Wait for the user to resume work."
                .to_owned()
        }
        ork_gate::Quiet::Paused { .. } if subagent || environment.is_worker => {
            "Paused for reboot. Return progress and next steps to your parent now and stop."
                .to_owned()
        }
        ork_gate::Quiet::Paused { .. } => format!(
            "Paused for reboot. Stop new work. Save one short, non-secret resume point with `{} gate --checkpoint 'progress and next step'` then end this turn. If already saved, just stop.",
            environment.program
        ),
    })
}

pub(super) fn yield_command(
    command: &ork_harness::Command,
    environment: &Environment,
) -> Option<String> {
    let subagent = command
        .session
        .as_ref()
        .is_some_and(|event| event.agent != event.id);
    let message = quiet_notice(environment, subagent)?;
    if !subagent
        && !environment.is_worker
        && ork_gate::during_pause(&command.line, &environment.program)
    {
        return None;
    }
    Some(message)
}

/// Why a command may not add a worktree where it would, and where that belongs.
pub(super) fn misplaced(
    command: &ork_harness::Command,
    environment: &Environment,
) -> Option<String> {
    let commands = ork_gate::commands(&command.line);
    let (directory, home) = (
        command.directory.as_deref()?,
        environment.user_home.as_deref(),
    );
    let commands = commands.iter().map(|it| (&*it.words, &*it.shell));
    let right = ork_worktree::misplaced(commands, directory, home)?;
    Some(texts::misplaced(&right, &environment.program))
}

pub(super) fn prompt_hint(
    event: &SessionEvent,
    environment: &Environment,
    deadline: std::time::Instant,
) -> Option<String> {
    let (variable, value) = environment.jev_bus.as_ref()?;
    if quiet_notice(environment, false).is_some() {
        return None;
    }
    event.jev_hint(
        Path::new("/usr/bin/secret-tool"),
        Path::new("/usr/bin/curl"),
        (variable, value),
        deadline,
    )
}

//! Where the agent of a run is: its session, and the terminal of Herdr that shows it.

use std::io;

use ork_delegation::{Record, Runs, Said};
use ork_harness::{Harness, Worker};
use ork_herdr::{Context, PaneError, Seat, Shown};
use ork_home::Home;
use ork_sessions::{Session, Sessions, State, key};

use crate::age::age;
use crate::cli::Request;
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::texts::{self, OUTSIDE};

/// Where the caller sits. Without a place beside it there is no pane.
pub(super) fn seat<'a>(
    own: Option<&Session>,
    environment: &'a Environment,
) -> Result<(&'a Context, Seat), Error> {
    let Some(context) = &environment.herdr else {
        let reason = "--pane needs Herdr, and this does not run in a terminal of it";
        return Err(Error::Pane(reason.to_owned()));
    };
    let seat = ork_herdr::seat(context, own.map(|own| own.id.as_str()));
    let seat = seat.map_err(|error| {
        let hint = match &error {
            PaneError::NoCore(_) => format!("\n{OUTSIDE}"),
            PaneError::NoTab | PaneError::InPane(_) => String::new(),
        };
        Error::Pane(format!("no pane for this: {error}{hint}"))
    })?;
    Ok((context, seat))
}

/// Refuses an account that only a key leads to. Whoever can ask the core about its terminals would see
/// that key.
pub(super) fn check_key(request: &Request, environment: &Environment) -> Result<(), Error> {
    let worker = request.harness.unwrap_or(Worker::ClaudeCode);
    let Some(variable) = environment.key_variable(worker) else {
        return Ok(());
    };
    Err(Error::Pane(format!(
        "no pane for this: {} would use {variable}, and ork does not pass a secret on to Herdr\nleave out \
         --pane, or unset that variable to use the login of {}",
        worker.name(),
        worker.program()
    )))
}

/// What the terminal of a run shows now. Nothing if Herdr does not say.
pub(super) fn shown(record: &Record, environment: &Environment) -> Option<Shown> {
    let place = environment.herdr.as_ref().zip(record.terminal.as_deref());
    place.and_then(|(context, terminal)| ork_herdr::look(context, terminal).ok())
}

/// The session that is open where a run had its own one, because the user has cleared that or gone on with
/// another conversation there.
pub(super) fn other_session(
    record: &Record,
    shown: Option<&Shown>,
    sessions: &Sessions,
) -> Option<Session> {
    let known = record.order.session.as_deref()?;
    let now = environment::now().as_secs();
    match shown {
        Some(Shown::Session(id)) if id != known => {
            let open = sessions.open(now).unwrap_or_default();
            open.into_iter().find(|it| it.id == *id)
        }
        // Herdr can be late, or not there.
        _ => sessions.successor(&key(&record.order.harness, known), now),
    }
}

/// The session that a run was about, if it is open.
pub(super) fn open_session(
    record: &Record,
    home: &Home,
    environment: &Environment,
) -> Result<Session, Error> {
    let order = &record.order;
    let sessions = Sessions::new(home.root());
    let shown = shown(record, environment);
    let known = order.session.as_deref();
    let is_elsewhere =
        || known.is_some_and(|id| terminal_with(id, environment).is_ok_and(|it| it.is_some()));
    if let Some(other) = other_session(record, shown.as_ref(), &sessions)
        && !is_elsewhere()
    {
        let program = &environment.program;
        return Err(Error::Pane(texts::replaced(
            record.id, &other.name, program,
        )));
    }
    let id = match (known, &shown) {
        (None, Some(Shown::Session(id))) => Some(id.as_str()),
        (None, Some(Shown::NoSession)) => {
            let terminal = record.terminal.as_deref().unwrap_or_default();
            return Err(Error::Pane(texts::no_session(record.id, terminal)));
        }
        _ => known,
    };
    let get = || id.and_then(|id| sessions.get(&order.harness, id, environment::now().as_secs()));
    let session = get().ok_or_else(|| Error::Pane(texts::closed(record, &environment.program)))?;
    if note_failure(&session, home) {
        return Ok(get().unwrap_or(session));
    }
    Ok(session)
}

/// The terminal that shows the session of a run now, so that its answer is heard there. Its user can have
/// resumed it in another one.
pub(super) fn terminal_for(
    record: &Record,
    session: &Session,
    environment: &Environment,
) -> Result<Option<String>, Error> {
    match terminal_with(&session.id, environment) {
        // The session files tell enough where nobody can ask Herdr.
        Err(_) => Ok(record.terminal.clone()),
        Ok(Some(terminal)) => Ok(Some(terminal)),
        Ok(None) => {
            let program = &environment.program;
            Err(Error::Pane(texts::hidden(
                record.id, &session.name, program,
            )))
        }
    }
}

/// The terminal with the label of a session, if there is one.
fn terminal_with(session: &str, environment: &Environment) -> io::Result<Option<String>> {
    let context = environment.herdr.as_ref();
    let context = context.ok_or(io::ErrorKind::NotConnected)?;
    ork_herdr::terminal_of(context, session)
}

/// Refuses a session on another account than the user has allowed for the run.
pub(super) fn check_account(record: &Record, session: &Session) -> Result<(), String> {
    let allowed = &record.order.account;
    if session.account == *allowed {
        return Ok(());
    }
    Err(texts::other_account(&session.account, allowed))
}

/// Notes that the turn of a session has failed, if its harness sends no event then and its file tells it.
/// The session is idle from here on, or nobody could wake it for the next try. True if it was so.
pub(super) fn note_failure(session: &Session, home: &Home) -> bool {
    let reason = || {
        let harness = Harness::from_name(&session.harness)?;
        harness.failed_turn(session.transcript.as_deref()?, session.since)
    };
    let Some(text) = (session.state == State::Working).then(reason).flatten() else {
        return false;
    };
    let now = environment::now().as_secs();
    let is_noted = Sessions::new(home.root()).note_failed_turn(session, now);
    // Two can find that out at the same time.
    if is_noted.unwrap_or(false) {
        let said = Said {
            at: now,
            text,
            is_failure: true,
        };
        // Whoever waits hears that there is no answer, whatever becomes of this.
        let _ = Runs::new(home.root()).note_said("", (&session.harness, &session.id), &said);
    }
    true
}

pub(super) fn whereabouts(record: &Record, session: &Session, command: &str) -> String {
    let id = record.id;
    let (activity, since) = session.activity();
    let time = age(environment::now().as_secs().saturating_sub(since));
    let place = record.terminal.as_ref();
    let place = place.map_or_else(String::new, |terminal| format!(" in the pane {terminal}"));
    let next = if record.seconds.is_some() {
        format!("to go on with it: {command} run --after {id} '...'")
    } else {
        format!("to tell it something: {command} run steer {id} '...'")
    };
    format!(
        "run {id} is {}{place}, {activity} for {time}\n{next}",
        session.name
    )
}

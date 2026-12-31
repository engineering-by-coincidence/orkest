//! ork run --pane: hand a task to an agent that works in a pane beside the caller, where its user sees it
//! and can type to it.
//!
//! The run lasts until the first turn ends. The session stays open, and takes more by mail.

mod wait;

use std::collections::BTreeMap;
use std::time::Duration;
use std::{fmt, io};

use ork_delegation::{Ending, Kind, Record, Run, RunError, Runs, Said, VARIABLE};
use ork_harness::{Opening, Worker};
use ork_herdr::{Context, Pane, PaneError, Seat, Shown};
use ork_home::Home;
use ork_mail::{Letter, USER};
use ork_sessions::{Session, Sessions, caption};
use serde::Serialize;

use self::wait::Wait;
use super::{Prepared, Report, conclusion, failure, introduction, prepare};
use crate::age::age;
use crate::cli::Request;
use crate::commands::remote::Origin;
use crate::commands::{home, mail, running, text};
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::output::{self, Format};
use crate::texts::OUTSIDE;

/// What someone sees who asks about a run in a pane. The rest is in the pane.
#[derive(Serialize)]
struct Overview {
    task: String,
    said: Vec<Said>,
    /// When this was so, in seconds since 1970.
    now: u64,
}

/// True for a run whose agent works in a pane, or did.
pub(crate) fn is_one(id: u32, environment: &Environment) -> bool {
    let runs = home(environment).map(|home| Runs::new(home.root()));
    runs.is_ok_and(|runs| runs.find(id).is_ok_and(|record| record.order.pane))
}

/// Refuses to go on with a session in another process while it is open in a pane.
pub(crate) fn leave_open_one(
    id: u32,
    origin: Origin<'_>,
    environment: &Environment,
) -> Result<(), Error> {
    if !is_one(id, environment) {
        return Ok(());
    }
    let home = home(environment)?;
    let record = find(id, &home, origin, environment)?;
    let Ok(session) = open_session(&record, &home, environment) else {
        return Ok(());
    };
    Err(Error::Pane(format!(
        "run {id} is still open in its pane, as {}\nto ask it something: {} run --after {id} '...'",
        session.name,
        origin.command(&environment.program)
    )))
}

/// Opens a pane for an agent that gets a task there, and shows its answer. False if there is none.
pub(crate) fn open(
    request: &Request,
    origin: Origin<'_>,
    format: Format,
    environment: &Environment,
) -> Result<bool, Error> {
    if environment.is_worker {
        return Err(Error::IsWorker);
    }
    let home = home(environment)?;
    let runs = Runs::new(home.root());
    let own = running(&Sessions::new(home.root()), environment);
    let (context, seat) = seat(own.as_ref(), environment)?;
    check_account(request, environment)?;
    let what = (Kind::Run, false, true);
    let mut prepared = prepare(what, request, origin, (&home, &runs), environment)?;
    // The core can have been started by a worker, or inside the gate.
    let variables = [VARIABLE, environment::GATE_HELD].map(Into::into);
    prepared.launcher.without.extend(variables);
    let opened = open_terminal(&prepared, (context, &seat), (&home, &runs), environment);
    let terminal = match opened {
        Ok(terminal) => terminal,
        Err(error) => {
            let reason = format!("could not open a pane: {error}");
            prepared.run.finish(Err(reason.clone()));
            return Err(Error::Pane(reason));
        }
    };
    let noted = prepared.run.set_terminal(&terminal);
    noted.map_err(|error| Error::Delegation(RunError::Start(error), None))?;
    output::note(&introduction(&prepared.run.record, &environment.program));
    output::note(&format!("it works in a pane of Herdr: {terminal}"));
    let waiting = Waiting {
        limit: request.limit,
        message: None,
        format,
        command: &environment.program,
    };
    waiting.show(prepared, &home, environment)
}

/// Tells the agent of an earlier run something more, and shows what it answers. False if there is
/// nothing.
pub(crate) fn go_on(
    id: u32,
    request: &Request,
    origin: Origin<'_>,
    format: Format,
    environment: &Environment,
) -> Result<bool, Error> {
    if environment.is_worker {
        return Err(Error::IsWorker);
    }
    let home = home(environment)?;
    let runs = Runs::new(home.root());
    let command = origin.command(&environment.program);
    let fail = |error| failure(error, &runs, &command);
    let record = runs.find(id).map_err(fail)?;
    let session = open_session(&record, &home, environment)?;
    if record.order.session.as_ref() != Some(&session.id) {
        runs.set_session(id, &session.id).map_err(fail)?;
    }
    // Whoever waits for its turn now would hear the end of another one.
    let is_in_it = |it: &Record| it.order.session.as_ref() == Some(&session.id);
    if let Some(other) = runs.going_on().into_iter().find(is_in_it) {
        return Err(fail(RunError::GoesOn(other.id)));
    }
    let what = (Kind::Run, false, true);
    let mut prepared = prepare(what, request, origin, (&home, &runs), environment)?;
    if let Some(terminal) = &record.terminal {
        let noted = prepared.run.set_terminal(terminal);
        noted.map_err(|error| fail(RunError::Start(error)))?;
    }
    let from = prepared.run.record.order.caller.clone();
    let sent = send(
        &prepared.prompt,
        from.as_deref(),
        session,
        &home,
        environment,
    );
    let sent = sent.inspect_err(|error| prepared.run.finish(Err(error.to_string())))?;
    output::note(&introduction(&prepared.run.record, &command));
    output::note(&sent.to_string());
    let waiting = Waiting {
        limit: request.limit,
        message: Some(&sent),
        format,
        command: &command,
    };
    waiting.show(prepared, &home, environment)
}

/// Tells the agent of a run something without waiting for what comes of it.
pub(crate) fn steer(
    id: u32,
    words: &[String],
    origin: Origin<'_>,
    environment: &Environment,
) -> Result<(), Error> {
    if environment.is_worker {
        return Err(Error::IsWorker);
    }
    let home = home(environment)?;
    let text = text(words)?;
    if text.is_empty() {
        return Err(Error::NoText);
    }
    let record = find(id, &home, origin, environment)?;
    let session = open_session(&record, &home, environment)?;
    let own = running(&Sessions::new(home.root()), environment);
    let from = origin
        .asked_by
        .or(own.as_ref().map(|own| own.name.as_str()));
    let sent = send(&text, from, session, &home, environment)?;
    output::note(&sent.to_string());
    Ok(())
}

/// Says where the agent of a run is, what it was told and what it has said. Whoever wants to see more
/// than that looks at its pane. False if it is gone and has said nothing.
pub(crate) fn follow(
    id: u32,
    origin: Origin<'_>,
    format: Format,
    environment: &Environment,
) -> Result<bool, Error> {
    let home = home(environment)?;
    let runs = Runs::new(home.root());
    let record = find(id, &home, origin, environment)?;
    let session = open_session(&record, &home, environment);
    let overview = Overview {
        task: runs.prompt(id).unwrap_or_default(),
        said: runs.said(id),
        now: environment::now().as_secs(),
    };
    let last = overview.said.last().map(|it| it.text.clone());
    let has_said = last.is_some();
    match format {
        Format::Text => output::emit(&overview, format)?,
        Format::Json => {
            let answer = runs.answer(id).or(last);
            output::emit(
                &Report {
                    record: record.clone(),
                    answer,
                },
                format,
            )?;
        }
    }
    let command = origin.command(&environment.program);
    match &session {
        Ok(session) => output::note(&whereabouts(&record, session, &command)),
        Err(error) => output::note(&error.to_string()),
    }
    Ok(has_said || session.is_ok())
}

/// Where the caller sits. Without a place beside it there is no pane.
fn seat<'a>(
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
fn check_account(request: &Request, environment: &Environment) -> Result<(), Error> {
    let worker = request.harness.unwrap_or(Worker::ClaudeCode);
    let account = environment.worker_account(worker);
    if !worker.account_variables().contains(&account.as_str()) {
        return Ok(());
    }
    Err(Error::Pane(format!(
        "no pane for this: {} would use {account}, and ork does not pass a secret on to Herdr\nleave out \
         --pane, or unset that variable to use the login of {}",
        worker.name(),
        worker.program()
    )))
}

/// Starts the agent in a terminal that Herdr shows as a pane, and returns its address.
fn open_terminal(
    prepared: &Prepared,
    (context, seat): (&Context, &Seat),
    (home, runs): (&Home, &Runs),
    environment: &Environment,
) -> io::Result<String> {
    let record = &prepared.run.record;
    let order = &record.order;
    let opened = prepared.launcher.open(&Opening {
        model: &order.model,
        effort: order.effort.as_deref(),
        text: &prepared.prompt,
    });
    // It finds the same programs as here, and its hooks report to the same ork.
    let mut env = BTreeMap::from([
        (
            "PATH".to_owned(),
            environment.path.to_string_lossy().into_owned(),
        ),
        (
            ork_home::VARIABLE.to_owned(),
            home.root().to_string_lossy().into_owned(),
        ),
    ]);
    env.extend(opened.variables);
    let pane = Pane {
        task: record.id,
        harness: &order.harness,
        model: &order.model,
        effort: order.effort.as_deref(),
        focus: &caption(&prepared.task),
        directory: &order.directory,
        argv: &opened.argv,
        env,
    };
    // Another one that is opened at the same time has to see this one, or both take the same place.
    let _turn = runs.turn()?;
    ork_herdr::open_pane(context, seat, &pane)
}

fn find(
    id: u32,
    home: &Home,
    origin: Origin<'_>,
    environment: &Environment,
) -> Result<Record, Error> {
    let runs = Runs::new(home.root());
    let command = origin.command(&environment.program);
    runs.find(id)
        .map_err(|error| failure(error, &runs, &command))
}

/// The session that a run was about, if it is open. Its user can have cleared it, so what the pane shows
/// counts more than what is on file.
fn open_session(record: &Record, home: &Home, environment: &Environment) -> Result<Session, Error> {
    let Record {
        id,
        order,
        terminal,
        ..
    } = record;
    let place = environment.herdr.as_ref().zip(terminal.as_deref());
    let shown = place.and_then(|(context, terminal)| ork_herdr::look(context, terminal).ok());
    let session = match &shown {
        Some(Shown::Session(session)) => Some(session),
        _ => order.session.as_ref(),
    };
    let now = environment::now().as_secs();
    let sessions = Sessions::new(home.root());
    let open = session.and_then(|session| sessions.get(&order.harness, session, now));
    open.ok_or_else(|| {
        if session.is_none() && shown == Some(Shown::NoSession) {
            let terminal = terminal.as_deref().unwrap_or_default();
            return Error::Pane(format!(
                "run {id} has no session so far\nits CLI may show a question in the pane {terminal}, and \
                 only its user can answer that"
            ));
        }
        let effort = order.effort.as_ref();
        let effort = effort.map_or_else(String::new, |effort| format!(" --effort {effort}"));
        Error::Pane(format!(
            "run {id} worked in a pane, and its session is closed\nfor a new one: {} run --pane --harness \
             {} --model {}{effort} '...'",
            environment.program, order.harness, order.model
        ))
    })
}

/// Sends something to the agent of a pane, in the name of a session or of the user.
fn send(
    text: &str,
    from: Option<&str>,
    to: Session,
    home: &Home,
    environment: &Environment,
) -> Result<mail::Report, Error> {
    let own = running(&Sessions::new(home.root()), environment);
    let own = own.filter(|own| Some(own.name.as_str()) == from);
    let letter = Letter {
        from: from.unwrap_or(USER),
        harness: own.as_ref().map(|own| own.harness.as_str()),
        text,
        is_quiet: false,
        to_project: false,
    };
    mail::pass_on(home, letter, to, environment)
}

fn whereabouts(record: &Record, session: &Session, command: &str) -> String {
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

/// How someone waits for the end of a turn.
struct Waiting<'a> {
    limit: Duration,
    /// What the turn begins with, if that was not the first prompt of the session.
    message: Option<&'a mail::Report>,
    format: Format,
    /// How the one who waits calls ork.
    command: &'a str,
}

impl Waiting<'_> {
    /// Waits, notes how it went, and shows the answer. False if there is none.
    fn show(
        &self,
        mut prepared: Prepared,
        home: &Home,
        environment: &Environment,
    ) -> Result<bool, Error> {
        if let Some(note) = &prepared.credit_note {
            output::note(note);
        }
        let runs = Runs::new(home.root());
        let caller = prepared.caller.as_ref();
        let ended = Wait::new(&mut prepared.run, caller, home, environment)
            .until_over(self.limit, self.message);
        let said = runs.said(prepared.run.record.id);
        let is_done = settle(&mut prepared.run, ended, &said);
        let mut record = prepared.run.record.clone();
        let report = Report {
            answer: runs.answer(record.id),
            record: record.clone(),
        };
        let has_answer = report.answer.is_some();
        if has_answer || matches!(self.format, Format::Json) {
            output::emit(&report, self.format)?;
        }
        if is_done && !has_answer {
            output::note(&match &record.order.caller {
                Some(caller) => format!("its report comes to {caller} by mail"),
                None => "its report is in its pane".to_owned(),
            });
        }
        if has_answer && said.len() > 1 {
            output::note(&format!(
                "that is the last of {} things that it said; to see all of them: {} run follow {}",
                said.len(),
                self.command,
                record.id
            ));
        }
        // Nobody can go on with a session that is closed.
        if open_session(&record, home, environment).is_err() {
            record.order.session = None;
        }
        output::note(&conclusion(&record, self.command));
        Ok(is_done)
    }
}

/// Notes how the wait ended. True if the agent has ended its turn as it should.
fn settle(run: &mut Run, ended: Result<Ending, String>, said: &[Said]) -> bool {
    let worker = Worker::from_name(&run.record.order.harness);
    let outcome = match (ended, said.last()) {
        (Ok(Ending::Done), Some(last)) => Ok(Some(last.text.as_str())),
        (Ok(Ending::Done), None) if worker.is_some_and(Worker::tells_answers) => {
            Err("its turn ended without an answer".to_owned())
        }
        (Ok(Ending::Done), None) => Ok(None),
        (Ok(Ending::Gone), _) => Err("its pane was closed before its turn was over".to_owned()),
        (Ok(Ending::TimeUp), _) => {
            Err("its time was up, but its session goes on in the pane".to_owned())
        }
        (Err(reason), _) => Err(reason),
    };
    let is_done = outcome.is_ok();
    run.finish(outcome);
    is_done
}

impl fmt::Display for Overview {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "it was told:\n\n{}", self.task.trim())?;
        self.said.iter().try_for_each(|said| {
            let time = age(self.now.saturating_sub(said.at));
            write!(formatter, "\n\nit said {time} ago:\n\n{}", said.text.trim())
        })
    }
}

//! One module per command. A command returns a typed report, or passes on what it runs.

mod delegate;
mod focus;
mod gate;
mod hook;
mod mail;
mod mcp;
mod models;
mod paths;
pub(crate) mod quota;
mod remote;
mod setup;
mod status;
mod worktree;

use std::io;
use std::process::ExitCode;

use ork_delegation::Kind;
use ork_harness::{Harness, Task, Worker};
use ork_home::Home;
use ork_sessions::{Session, Sessions};

use self::remote::Origin;
use crate::cli::{Cli, Command, Request, RunAction};
use crate::environment::{self, Caller, Environment};
use crate::error::Error;
use crate::output::{self, Format};

pub(crate) fn run(cli: &Cli, environment: &Environment) -> Result<ExitCode, Error> {
    check_opencode(&cli.command, environment)?;
    let format = Format::from_json_flag(cli.json);
    let origin = Origin::of(cli, environment)?;
    if let Some(code) = hold_delegation(&cli.command, environment)? {
        return Ok(code);
    }
    if let Some(code) = remote::run(cli, format, environment)? {
        return Ok(code);
    }
    match &cli.command {
        Command::Consult { web, request } => consult(*web, request, origin, format, environment),
        Command::Focus { text } => {
            output::emit(&focus::run(text, environment)?, format)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Gate(options) => gate::run(options, format, environment),
        Command::Hook { harness } => {
            let (answer, taken) = hook::run(*harness, environment)?;
            answer.as_ref().map(output::answer).transpose()?;
            let _ = taken.map(ork_mail::Taken::commit);
            Ok(ExitCode::SUCCESS)
        }
        Command::Mail { action } => {
            let report = mail::run(action, origin, environment)?;
            output::emit(&report, format)?;
            let _ = report.into_taken().map(ork_mail::Taken::commit);
            Ok(ExitCode::SUCCESS)
        }
        Command::Mcp { harness } => mcp::run(*harness, environment).map(|()| ExitCode::SUCCESS),
        Command::Models { harness } => {
            let report = models::run(*harness, environment)?;
            output::emit(&report, format)?;
            Ok(success(report.is_complete))
        }
        Command::Quota {
            refresh,
            cached,
            harness,
            session,
            label,
        } => {
            if let (Some(harness), Some(session)) = (harness, session) {
                quota::for_session(*harness, session, *label, environment)?;
            } else {
                output::emit(&quota::run(*refresh, *cached, environment)?, format)?;
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Paths => {
            output::emit(&paths::run(environment)?, format)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Run {
            pane,
            action,
            request,
        } => {
            let what = (*pane, action.as_ref(), request.as_ref());
            run_task(what, origin, format, environment)
        }
        Command::Setup { check, remove } => {
            let task = match (check, remove) {
                (true, _) => Task::Check,
                (_, true) => Task::Remove,
                _ => Task::Install,
            };
            let report = setup::run(task, environment)?;
            output::emit(&report, format)?;
            Ok(success(report.is_good))
        }
        Command::Status => {
            output::emit(&status::run(environment)?, format)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Worktree { all, tidy } => worktrees(*all, *tidy, format, environment),
    }
}

/// Check explicit requests before forwarding, reading stdin or handling a hook.
fn check_opencode(command: &Command, environment: &Environment) -> Result<(), Error> {
    if !environment.opencode_disabled() {
        return Ok(());
    }
    let explicit = match command {
        Command::Hook { harness } | Command::Mcp { harness } => *harness == Harness::OpenCode,
        Command::Quota { harness, .. } => *harness == Some(Harness::OpenCode),
        Command::Models { harness } => *harness == Some(Worker::OpenCode),
        Command::Consult { request, .. }
        | Command::Run {
            request: Some(request),
            ..
        } => request.harness == Some(Worker::OpenCode),
        _ => false,
    };
    if explicit || environment.called_by_opencode() {
        return Err(Error::OpenCodeDisabled);
    }
    Ok(())
}

/// Lists the worktrees, or removes what nobody needs without a word.
fn worktrees(
    all: bool,
    tidy: bool,
    format: Format,
    environment: &Environment,
) -> Result<ExitCode, Error> {
    if tidy {
        worktree::tidy(environment)?;
    } else {
        output::emit(&worktree::run(all, environment)?, format)?;
    }
    Ok(ExitCode::SUCCESS)
}

/// Asks a question. A session that is open in a pane cannot answer it in another process.
fn consult(
    web: bool,
    request: &Request,
    origin: Origin<'_>,
    format: Format,
    environment: &Environment,
) -> Result<ExitCode, Error> {
    if let Some(id) = request.after {
        delegate::pane::leave_open_one(id, origin, environment)?;
    }
    let what = (Kind::Consult, web);
    let is_answered = delegate::run(what, request, origin, format, environment)?;
    Ok(success(is_answered))
}

/// Hands out a task, or does something about one. It fails if there is no answer.
fn run_task(
    (pane, action, request): (bool, Option<&RunAction>, Option<&Request>),
    origin: Origin<'_>,
    format: Format,
    environment: &Environment,
) -> Result<ExitCode, Error> {
    let is_in_pane = |id: &u32| delegate::pane::is_one(*id, environment);
    let is_answered = match (action, request) {
        (Some(RunAction::Follow { id, .. }), _) if is_in_pane(id) => {
            delegate::pane::follow(*id, origin, format, environment)?
        }
        (Some(RunAction::Steer { id, text }), _) if is_in_pane(id) => {
            delegate::pane::steer(*id, text, origin, environment)?;
            true
        }
        (Some(RunAction::Follow { id, view }), _) => {
            delegate::follow(*id, *view, origin, format, environment)?
        }
        (Some(RunAction::Steer { id, text }), _) => {
            delegate::steer(*id, text, origin, environment)?;
            true
        }
        (None, Some(request)) if pane => {
            delegate::pane::open(request, origin, format, environment)?
        }
        (None, Some(request)) => {
            if let Some(id) = request.after.filter(|id| is_in_pane(id)) {
                let answered = delegate::pane::go_on(id, request, origin, format, environment)?;
                return Ok(success(answered));
            }
            delegate::run((Kind::Run, false), request, origin, format, environment)?
        }
        (None, None) => return Err(Error::NoText),
    };
    Ok(success(is_answered))
}

fn hold_delegation(
    command: &Command,
    environment: &Environment,
) -> Result<Option<ExitCode>, Error> {
    if matches!(
        command,
        Command::Consult { .. } | Command::Run { action: None, .. }
    ) && let Some(quiet) = ork_gate::Gate::new(home(environment)?.root())
        .quiet()
        .map_err(Error::Look)?
    {
        return Ok(Some(gate::deferred(quiet.reason())));
    }
    Ok(None)
}

fn success(it_is: bool) -> ExitCode {
    if it_is {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// A text from the command line. A "-" at its end stands for what comes on standard input.
fn text(words: &[String]) -> Result<String, Error> {
    let (words, input) = match words {
        [words @ .., last] if last == "-" => {
            let input = io::read_to_string(io::stdin());
            (words, input.map_err(Error::Input)?)
        }
        _ => (words, String::new()),
    };
    let text = format!("{}\n\n{input}", words.join(" "));
    Ok(text.trim().to_owned())
}

/// The session whose agent runs this command.
fn own(sessions: &Sessions, environment: &Environment) -> Result<Session, Error> {
    if environment.is_worker || environment.session_variables().is_empty() {
        return Err(Error::NoSession);
    }
    let own = running(sessions, environment);
    own.ok_or_else(|| Error::UnknownSession(environment.program.clone()))
}

/// The same, if there is one and its hooks have reported it.
fn running(sessions: &Sessions, environment: &Environment) -> Option<Session> {
    let ids = environment.callers.iter();
    let ids: Vec<_> = ids.map(|it| (it.harness.name(), it.id.as_str())).collect();
    let session = sessions.innermost(&ids, environment::now().as_secs())?;
    note_route(&session, sessions, environment);
    Some(session)
}

/// Notes what leads to a session, if this process is one of its own. Nobody else knows.
fn note_route(session: &Session, sessions: &Sessions, environment: &Environment) {
    let is_it = |caller: &&Caller| {
        caller.harness.name() == session.harness
            && caller.id == session.id
            && !caller.route.is_empty()
    };
    if let Some(caller) = environment.callers.iter().find(is_it) {
        // It costs no more than that nobody can wake the session. A sandbox can forbid it.
        let _ = sessions.set_route(session, &caller.route);
    }
}

fn home(environment: &Environment) -> Result<Home, Error> {
    Ok(environment.home()?)
}

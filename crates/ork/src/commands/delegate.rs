//! ork run and ork consult: hand a task or a question to another model, through its own CLI.

mod labels;
pub(crate) mod pane;
mod policy;
mod watch;

use std::path::Path;
use std::time::Duration;
use std::{fmt, io, thread};

use ork_delegation::{
    Extras, Kind, Order, Record, Run, RunError, Runs, Standing, Steered, real_directory,
    verify_codex_log,
};
use ork_gate::Gate;
use ork_harness::{Launcher, Worker};
use ork_home::Home;
use ork_sessions::{Session, Sessions, worktree};
use rustix::process::{Signal, kill_current_process_group};
use serde::Serialize;

use self::policy::{check_allowance, check_policy, watched_codex_home};
use self::watch::End;
use crate::age::age;
use crate::cli::Request;
use crate::commands::remote::Origin;
use crate::commands::{home, running, text};
use crate::environment::{self, Environment, Pages};
use crate::error::Error;
use crate::herdr;
use crate::output::{self, Format, Terminal};
use crate::texts;

/// A run that is over so soon after its start gets no pages. The terminal that Herdr opens for a
/// worker can come up after one that failed at once, and has to close by itself.
const NEW: u64 = 30;

#[derive(Serialize)]
struct Report {
    #[serde(flatten)]
    record: Record,
    answer: Option<String>,
}

struct Prepared {
    launcher: Launcher,
    run: Run,
    task: String,
    prompt: String,
    caller: Option<Session>,
    credit_note: Option<String>,
    /// True when the user lets agents in a pane work there without asking.
    yolo: bool,
}

/// Lets a worker do what is requested, and shows its answer. False if there is none.
pub(crate) fn run(
    (kind, web): (Kind, bool),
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
    let what = (kind, web, false);
    let mut prepared = prepare(what, request, origin, (&home, &runs), environment)?;
    herdr::spawn_worker(
        &home,
        &prepared.run.record,
        prepared.caller.as_ref(),
        &prepared.task,
        environment,
    );
    output::note(&introduction(&prepared.run.record, &command));
    if let Some(note) = &prepared.credit_note {
        output::note(note);
    }
    if kind == Kind::Consult
        && prepared.launcher.worker == Worker::Antigravity
        && !prepared.run.record.order.web
    {
        output::note("antigravity cannot switch web search off; this model may search");
    }
    let answer = prepared.run.work(
        &prepared.launcher,
        &prepared.prompt,
        texts::AFTER_REFUSAL,
        texts::addition,
        request.limit,
    );
    let report = Report {
        answer: answer.map_err(|error| failure(error, &runs, &command))?,
        record: prepared.run.record.clone(),
    };
    // Claude Code takes its usual effort when it does not know the one that it gets, and only says so on
    // its standard error. Codex writes something there in most runs.
    if prepared.launcher.worker == Worker::ClaudeCode
        && report.answer.is_some()
        && let Some(warning) = prepared.run.complaint()
    {
        output::note(&warning);
    }
    if report.answer.is_some() || matches!(format, Format::Json) {
        output::emit(&report, format)?;
    }
    output::note(&conclusion(&report.record, &command));
    Ok(report.answer.is_some())
}

fn prepare(
    (kind, web, pane): (Kind, bool, bool),
    request: &Request,
    origin: Origin<'_>,
    (home, runs): (&Home, &Runs),
    environment: &Environment,
) -> Result<Prepared, Error> {
    let task = text(&request.text)?;
    if task.is_empty() {
        return Err(Error::NoText);
    }
    if pane {
        pane::check_task(&task, request.after.is_some())?;
    }
    let program = &environment.program;
    let command = origin.command(program);
    let (launcher, mut order) = match request.after {
        Some(id) => resume(id, runs, &command, environment)?,
        None => begin(kind, request, environment)?,
    };
    let continues_same = order.after.is_some() && order.kind == kind;
    order.kind = kind;
    order.web = kind == Kind::Consult && web;
    order.pane = pane;
    let caller = running(&Sessions::new(home.root()), environment);
    let name = caller.as_ref().map(|own| own.name.as_str());
    order.caller = origin.asked_by.or(name).map(str::to_owned);
    order.directory = real_directory(&order.directory)
        .map_err(|error| no_directory(&order.directory, error, origin))?;
    let (Extras { credits, yolo }, policy_file) = check_policy(&order, environment)?;
    let fail = |error| failure(error, runs, &command);
    if kind == Kind::Run
        && let Some((id, root)) = runs.active_in_worktree(&order.directory, worktree)
    {
        return Err(fail(RunError::SameWorktree(id, root)));
    }
    let (credit_note, allowance_for) =
        check_allowance(&launcher, &order, credits, &policy_file, home, environment)?;
    let codex_watch = watched_codex_home(&launcher, &order, credits, environment);
    if allowance_for.is_none()
        && let Some(ref codex_home) = codex_watch
        && let Err(error) = verify_codex_log(codex_home, order.session.as_deref())
    {
        let reason = format!(
            "could not read the quota on the account of {}, and cannot watch its session log: {error}",
            order.account
        );
        return Err(Error::AllowanceUsedUp(reason));
    }
    let mut run = runs
        .begin(order, environment::now().as_secs(), worktree, |it| {
            is_open(it, home)
        })
        .map_err(fail)?;
    let files = (kind == Kind::Run && !continues_same)
        .then(|| {
            ork_worktree::populate(
                &run.record.order.directory,
                environment.find("git").as_deref(),
            )
        })
        .as_ref()
        .and_then(texts::copied_files);
    // One that goes on with the same kind of work knows the rules.
    let prompt = match (continues_same, pane) {
        (true, true) => texts::pane_more(&run.record.order, &task, program),
        (true, false) => task.clone(),
        (false, true) => texts::pane_task(&run.record.order, files.as_deref(), &task, program),
        (false, false) => {
            let new_thread = request.after.is_none();
            texts::order(kind, files.as_deref(), &task, program, new_thread)
        }
    };
    run.set_prompt(&prompt)
        .map_err(RunError::Start)
        .map_err(fail)?;
    if let Some(codex_home) = codex_watch {
        run.stop_on_credits(&codex_home, allowance_for);
    }
    Ok(Prepared {
        launcher,
        run,
        task,
        prompt,
        caller,
        credit_note,
        yolo,
    })
}

/// True as long as someone can go on with the session of a run in its pane.
fn is_open(record: &Record, home: &Home) -> bool {
    let (order, now) = (&record.order, environment::now().as_secs());
    let sessions = Sessions::new(home.root());
    let session = order.session.as_deref();
    session.is_some_and(|id| sessions.get(&order.harness, id, now).is_some())
}

/// Shows what a worker does until it has ended, on pages if someone wants that and can see them.
/// False if there is no answer.
pub(crate) fn follow(
    id: u32,
    on_pages: bool,
    origin: Origin<'_>,
    format: Format,
    environment: &Environment,
) -> Result<bool, Error> {
    let home = home(environment)?;
    let runs = Runs::new(home.root());
    let command = origin.command(&environment.program);
    let find = || {
        let record = runs.find(id);
        record.map_err(|error| failure(error, &runs, &command))
    };
    let mut record = find()?;
    if runs.standing(&record) == Standing::Stopped {
        // It may have ended between the two. Nobody changes the record after that.
        record = find()?;
    }
    let age = environment::now().as_secs().saturating_sub(record.started);
    let has_pages = on_pages
        && matches!(format, Format::Text)
        && environment.pages != Pages::None
        && Terminal::is_there()
        && (age >= NEW || runs.standing(&record) == Standing::GoesOn);
    if has_pages {
        match watch::watch(&runs, &record, Gate::new(home.root()), environment)? {
            End::Over => {}
            End::Closed => {
                output::note(&format!(
                    "run {id} goes on\nto watch it again: {command} run follow {id} --view"
                ));
                return Ok(true);
            }
            End::Interrupted => {
                // The terminal did not send this, because the pages had taken it over.
                let _ = kill_current_process_group(Signal::INT);
                // Another thread may be the one that gets it.
                thread::sleep(Duration::from_secs(1));
                return Ok(false);
            }
        }
    } else {
        print_log(id, &runs, format)?;
    }
    let report = Report {
        record: find()?,
        answer: runs.answer(id),
    };
    if matches!(format, Format::Json) {
        output::emit(&report, format)?;
    }
    output::note(&conclusion(&report.record, &command));
    Ok(report.answer.is_some())
}

/// Passes on the log of a run until that has ended.
fn print_log(id: u32, runs: &Runs, format: Format) -> Result<(), Error> {
    let mut shown = Ok(());
    let mut follower = output::Follower::new();
    let looked = runs.follow(id, |news| {
        if matches!(format, Format::Text) {
            shown = follower.passage(news);
        }
        shown.is_ok()
    });
    looked.map_err(Error::Look)?;
    Ok(shown?)
}

/// Tells a worker something while it works.
pub(crate) fn steer(
    id: u32,
    words: &[String],
    origin: Origin<'_>,
    environment: &Environment,
) -> Result<(), Error> {
    if environment.is_worker {
        return Err(Error::IsWorker);
    }
    let runs = Runs::new(home(environment)?.root());
    let text = text(words)?;
    if text.is_empty() {
        return Err(Error::NoText);
    }
    let command = origin.command(&environment.program);
    let steered = runs
        .steer(id, &text)
        .map_err(|error| failure(error, &runs, &command))?;
    let note = match steered {
        Steered::Arrived => format!("run {id} was interrupted, and goes on with that"),
        Steered::Interrupting => {
            format!("run {id}: the agent is being interrupted, and gets this when it goes on")
        }
    };
    output::note(&note);
    Ok(())
}

fn no_directory(directory: &Path, error: io::Error, origin: Origin<'_>) -> Error {
    let error = Error::NoDirectory(directory.to_path_buf(), error);
    let Some(host) = origin.asked_as else {
        return error;
    };
    Error::Remote(format!(
        "on {host}, {error}\nif the checkout has another place there, name it with `--in <directory>`"
    ))
}

fn check_model(worker: Worker, model: &str) -> Result<(), Error> {
    if worker == Worker::OpenCode
        && let Some(native) = Worker::native_for(model)
    {
        return Err(Error::NativeHarness {
            model: model.to_owned(),
            worker: native,
        });
    }
    Ok(())
}

/// What went wrong with a run, and what helps instead.
fn failure(error: RunError, runs: &Runs, program: &str) -> Error {
    let way_out = match &error {
        RunError::GoesOn(id) => Some(format!(
            "to tell it something: {program} run steer {id} '...'"
        )),
        RunError::SameWorktree(id, _) => {
            let is_in_pane = runs.find(*id).is_ok_and(|it| it.order.pane);
            let what = if is_in_pane { "look at" } else { "wait for" };
            Some(format!(
                "{what} it with {program} run follow {id}, or use another worktree"
            ))
        }
        RunError::HasEnded(id) | RunError::Failed(id, _) => {
            let record = runs.find(*id).ok();
            record.and_then(|record| next(&record, program))
        }
        _ => None,
    };
    Error::Delegation(error, way_out)
}

/// Who gets something new to do, and where.
fn begin(
    kind: Kind,
    request: &Request,
    environment: &Environment,
) -> Result<(Launcher, Order), Error> {
    let worker = request.harness.unwrap_or(Worker::ClaudeCode);
    let model = request.model.clone().unwrap_or_default();
    check_model(worker, &model)?;
    let launcher = launcher(worker, environment)?;
    let here = environment.directory.clone().unwrap_or_default();
    let order = Order {
        kind,
        harness: worker.name().to_owned(),
        model,
        effort: request.effort.clone(),
        directory: request
            .directory
            .as_ref()
            .map_or_else(|| here.clone(), |it| here.join(it)),
        home: launcher.home.clone(),
        account: environment.account(&launcher),
        caller: None,
        after: None,
        session: None,
        web: false,
        pane: false,
    };
    Ok((launcher, order))
}

/// Who goes on with an earlier run. That is the same session, so it has to be the same home.
fn resume(
    id: u32,
    runs: &Runs,
    command: &str,
    environment: &Environment,
) -> Result<(Launcher, Order), Error> {
    let order = runs.resume(id);
    let order = order.map_err(|error| failure(error, runs, command))?;
    let worker = Worker::from_name(&order.harness);
    let worker = worker.ok_or(Error::Delegation(RunError::Unknown(id), None))?;
    check_model(worker, &order.model)?;
    let mut launcher = launcher(worker, environment)?;
    launcher.home.clone_from(&order.home);
    let account = environment.account(&launcher);
    if account != order.account {
        let error = RunError::OtherAccount(id, order.account, account);
        return Err(Error::Delegation(error, None));
    }
    Ok((launcher, order))
}

fn launcher(worker: Worker, environment: &Environment) -> Result<Launcher, Error> {
    // With --after the worker is known only once its saved order has been read.
    if worker == Worker::OpenCode && environment.opencode_disabled() {
        return Err(Error::OpenCodeDisabled);
    }
    let launcher = environment.launcher(worker);
    launcher.ok_or_else(|| Error::NoWorker(vec![worker.program()]))
}

fn introduction(record: &Record, program: &str) -> String {
    let Record { id, order, .. } = record;
    let effort = order.effort.as_ref();
    let effort = effort.map_or_else(String::new, |effort| format!(" with effort {effort}"));
    let what = format!(
        "run {id}: {} {}{effort}, on the account of {}, in {}",
        order.harness,
        order.model,
        order.account,
        order.directory.display()
    );
    match order.kind {
        Kind::Consult => what,
        Kind::Run => format!(
            "{what}\nto watch it: {program} run follow {id}\nto tell it something: {program} run steer \
             {id} '...'"
        ),
    }
}

fn conclusion(record: &Record, program: &str) -> String {
    let id = record.id;
    let outcome = match (record.seconds.map(age), &record.failure) {
        (Some(time), None) => format!("run {id} ended after {time}"),
        (Some(time), Some(reason)) => format!("error: run {id} failed after {time}: {reason}"),
        (None, _) => format!("error: run {id} was stopped from outside"),
    };
    let next = next(record, program).map(|next| format!("\n{next}"));
    outcome + &next.unwrap_or_default()
}

/// How to go on with a run, if that is possible.
fn next(record: &Record, program: &str) -> Option<String> {
    record.order.session.as_ref()?;
    let command = match record.order.kind {
        Kind::Consult => "consult",
        Kind::Run => "run",
    };
    let id = record.id;
    Some(format!(
        "to go on with it: {program} {command} --after {id} '...'"
    ))
}

impl fmt::Display for Report {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let answer = self.answer.as_deref().unwrap_or_default();
        formatter.write_str(answer.trim())
    }
}

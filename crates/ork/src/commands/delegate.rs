//! ork run and ork consult: hand a task or a question to another model, through its own CLI.

use std::{fmt, io};

use ork_delegation::{Kind, Order, Policy, Record, RunError, Runs, real_directory};
use ork_harness::{Launcher, Worker};
use ork_sessions::{Sessions, in_main_worktree};
use serde::Serialize;

use crate::age::age;
use crate::cli::Request;
use crate::commands::{home, running, text};
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::output::{self, Format};
use crate::texts;

#[derive(Serialize)]
struct Report {
    #[serde(flatten)]
    record: Record,
    answer: Option<String>,
}

/// Lets a worker do what is requested, and shows its answer. False if there is none.
pub(crate) fn run(
    kind: Kind,
    request: &Request,
    format: Format,
    environment: &Environment,
) -> Result<bool, Error> {
    if environment.is_worker {
        return Err(Error::IsWorker);
    }
    let home = home(environment)?;
    let runs = Runs::new(home.root());
    let text = text(&request.text)?;
    if text.is_empty() {
        return Err(Error::NoText);
    }
    let (launcher, mut order) = match request.after {
        Some(id) => resume(id, &runs, environment)?,
        None => begin(kind, request, environment)?,
    };
    let continues_same = order.after.is_some() && order.kind == kind;
    order.kind = kind;
    order.caller = running(&Sessions::new(home.root()), environment).map(|own| own.name);
    order.directory = real_directory(&order.directory)
        .map_err(|error| Error::NoDirectory(order.directory.clone(), error))?;
    check(&order, environment)?;
    let files = (kind == Kind::Run && !continues_same)
        .then(|| ork_worktree::populate(&order.directory, environment.find("git").as_deref()))
        .as_ref()
        .and_then(texts::copied_files);
    // One that goes on with the same kind of work knows the rules.
    let text = if continues_same {
        text
    } else {
        texts::order(kind, files.as_deref(), &text, &environment.program)
    };
    let now = environment::now().as_secs();
    let program = &environment.program;
    let fail = |error| failure(error, &runs, program);
    let mut run = runs.begin(order, &text, now).map_err(fail)?;
    output::note(&introduction(&run.record, program));
    let answer = run.work(&launcher, &text, texts::AFTER_REFUSAL, request.limit);
    let report = Report {
        answer: answer.map_err(fail)?,
        record: run.record.clone(),
    };
    // Claude Code takes its usual effort when it does not know the one that it gets, and only says so on
    // its standard error. Codex writes something there in most runs.
    if launcher.worker == Worker::ClaudeCode
        && report.answer.is_some()
        && let Some(warning) = run.complaint()
    {
        output::note(&warning);
    }
    if report.answer.is_some() || matches!(format, Format::Json) {
        output::emit(&report, format)?;
    }
    output::note(&conclusion(&report.record, program));
    Ok(report.answer.is_some())
}

/// Shows what a worker does until it has ended. False if there is no answer.
pub(crate) fn follow(id: u32, format: Format, environment: &Environment) -> Result<bool, Error> {
    let runs = Runs::new(home(environment)?.root());
    let find = || {
        let record = runs.find(id);
        record.map_err(|error| failure(error, &runs, &environment.program))
    };
    find()?;
    let mut shown = Ok(());
    let looked = runs.follow(id, |news| {
        if matches!(format, Format::Text) {
            shown = output::passage(news);
        }
        shown.is_ok()
    });
    looked.map_err(Error::Look)?;
    shown?;
    let report = Report {
        record: find()?,
        answer: runs.answer(id),
    };
    if matches!(format, Format::Json) {
        output::emit(&report, format)?;
    }
    output::note(&conclusion(&report.record, &environment.program));
    Ok(report.answer.is_some())
}

/// Tells a worker something while it works.
pub(crate) fn steer(id: u32, words: &[String], environment: &Environment) -> Result<(), Error> {
    let runs = Runs::new(home(environment)?.root());
    let text = text(words)?;
    if text.is_empty() {
        return Err(Error::NoText);
    }
    let told = runs.steer(id, &texts::addition(&text));
    told.map_err(|error| failure(error, &runs, &environment.program))?;
    output::note(&format!("run {id} was interrupted, and goes on with that"));
    Ok(())
}

/// Refuses what the user does not allow to be used there.
fn check(order: &Order, environment: &Environment) -> Result<(), Error> {
    let user_home = environment.user_home.as_deref();
    let user_home = user_home.ok_or_else(|| io::Error::other("HOME is not an absolute path"));
    let policy = user_home.and_then(Policy::read).map_err(Error::Policy)?;
    // A worktree can be anywhere, and still belongs to its repository.
    let places = [&*order.directory, &in_main_worktree(&order.directory)];
    policy.check(order, &places).map_err(Error::NotAllowed)
}

/// What went wrong with a run, and what helps instead.
fn failure(error: RunError, runs: &Runs, program: &str) -> Error {
    let way_out = match error {
        RunError::GoesOn(id) => Some(format!(
            "to tell it something: {program} run steer {id} '...'"
        )),
        RunError::HasEnded(id) => {
            let record = runs.find(id).ok();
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
    let launcher = launcher(worker, environment)?;
    let here = environment.directory.clone().unwrap_or_default();
    let order = Order {
        kind,
        harness: worker.name().to_owned(),
        model: request.model.clone().unwrap_or_default(),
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
    };
    Ok((launcher, order))
}

/// Who goes on with an earlier run. That is the same session, so it has to be the same home.
fn resume(id: u32, runs: &Runs, environment: &Environment) -> Result<(Launcher, Order), Error> {
    let order = runs.resume(id);
    let order = order.map_err(|error| failure(error, runs, &environment.program))?;
    let worker = Worker::from_name(&order.harness);
    let worker = worker.ok_or(Error::Delegation(RunError::Unknown(id), None))?;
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

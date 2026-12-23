//! ork consult: ask another model, which can read but change nothing.

use std::{fmt, fs};

use ork_delegation::{Order, Record, Runs};
use ork_harness::{Launcher, Worker};
use ork_sessions::Sessions;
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
    /// What someone reads after the answer.
    #[serde(skip)]
    conclusion: String,
}

/// Asks, and shows the answer. False if there is none.
pub(crate) fn run(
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
        None => begin(request, environment)?,
    };
    // One that goes on knows the rules.
    let text = match order.after {
        Some(_) => text,
        None => texts::question(&text),
    };
    order.caller = running(&Sessions::new(home.root()), environment).map(|own| own.name);
    order.directory = fs::canonicalize(&order.directory)
        .map_err(|error| Error::NoDirectory(order.directory.clone(), error))?;
    let now = environment::now().as_secs();
    let mut run = runs.begin(order, &text, now).map_err(Error::Delegate)?;
    output::note(&introduction(&run.record));
    let answer = run.work(&launcher, &text, request.limit);
    let report = Report {
        conclusion: conclusion(&run.record, &environment.program),
        record: run.record.clone(),
        answer: answer.map_err(Error::Delegate)?,
    };
    if report.answer.is_some() || matches!(format, Format::Json) {
        output::emit(&report, format)?;
    }
    output::note(&report.conclusion);
    Ok(report.answer.is_some())
}

/// Who gets a new question, and where.
fn begin(request: &Request, environment: &Environment) -> Result<(Launcher, Order), Error> {
    let worker = request.harness.unwrap_or(Worker::ClaudeCode);
    let launcher = launcher(worker, environment)?;
    let here = environment.directory.clone().unwrap_or_default();
    let order = Order {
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
    let former = runs.find(id).map_err(Error::Look)?;
    let former = former.ok_or(Error::NoRun(id))?.order;
    if former.session.is_none() {
        return Err(Error::NoConversation(id));
    }
    let worker = Worker::from_name(&former.harness).ok_or(Error::NoRun(id))?;
    let mut launcher = launcher(worker, environment)?;
    launcher.home.clone_from(&former.home);
    let order = Order {
        account: environment.account(&launcher),
        after: Some(id),
        ..former
    };
    Ok((launcher, order))
}

fn launcher(worker: Worker, environment: &Environment) -> Result<Launcher, Error> {
    let launcher = environment.launcher(worker);
    launcher.ok_or_else(|| Error::NoWorker(vec![worker.program()]))
}

fn introduction(record: &Record) -> String {
    let Record { id, order, .. } = record;
    let effort = order.effort.as_ref();
    let effort = effort.map_or_else(String::new, |effort| format!(" with effort {effort}"));
    format!(
        "run {id}: {} {}{effort}, on the account of {}, in {}",
        order.harness,
        order.model,
        order.account,
        order.directory.display()
    )
}

fn conclusion(record: &Record, program: &str) -> String {
    let time = age(record.seconds.unwrap_or_default());
    let outcome = match &record.failure {
        Some(reason) => format!("error: no answer after {time}: {reason}"),
        None => format!("answered after {time}"),
    };
    let next = record.order.session.as_ref().map(|_| {
        let id = record.id;
        format!("\nto go on with it: {program} consult --after {id} '...'")
    });
    outcome + &next.unwrap_or_default()
}

impl fmt::Display for Report {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let answer = self.answer.as_deref().unwrap_or_default();
        formatter.write_str(answer.trim())
    }
}

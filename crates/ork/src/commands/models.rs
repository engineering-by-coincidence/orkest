//! ork models: what each CLI on this machine offers.

use std::{fmt, thread};

use ork_harness::{CallError, Launcher, Model, Worker};
use serde::Serialize;

use crate::environment::Environment;
use crate::error::Error;
use crate::output;
use crate::table::Table;
use crate::texts::OUTSIDE;

#[derive(Serialize)]
pub(crate) struct Report {
    models: Vec<Row>,
    /// False when a CLI did not say what it offers.
    #[serde(skip)]
    pub(crate) is_complete: bool,
}

#[derive(Serialize)]
struct Row {
    harness: &'static str,
    #[serde(flatten)]
    model: Model,
}

pub(crate) fn run(only: Option<Worker>, environment: &Environment) -> Result<Report, Error> {
    let workers = only.map_or_else(|| Worker::ALL.to_vec(), |worker| vec![worker]);
    let installed: Vec<(Worker, Launcher)> = workers
        .iter()
        .filter_map(|worker| Some((*worker, environment.launcher(*worker)?)))
        .collect();
    if installed.is_empty() {
        let programs = workers.into_iter().map(Worker::program);
        return Err(Error::NoWorker(programs.collect()));
    }
    let mut report = Report {
        models: Vec::new(),
        is_complete: true,
    };
    for ((worker, _), answer) in installed.iter().zip(ask(&installed)) {
        let harness = worker.name();
        match answer {
            Ok(models) => {
                let rows = models.into_iter().map(|model| Row { harness, model });
                report.models.extend(rows);
            }
            Err(error) => {
                output::note(&format!("{harness} {error}"));
                report.is_complete = false;
            }
        }
    }
    if !report.is_complete {
        output::note(OUTSIDE);
    }
    Ok(report)
}

/// Asks all of them at the same time, because some have to ask their vendor.
fn ask(workers: &[(Worker, Launcher)]) -> Vec<Result<Vec<Model>, CallError>> {
    thread::scope(|scope| {
        let mut asked = Vec::new();
        for (worker, launcher) in workers {
            asked.push(scope.spawn(|| worker.models(launcher)));
        }
        let answers = asked.into_iter().map(thread::ScopedJoinHandle::join);
        answers
            .map(|answer| answer.unwrap_or(Err(CallError::Slow)))
            .collect()
    })
}

impl fmt::Display for Report {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rows = self.models.iter().map(|row| {
            [
                row.harness.to_owned(),
                row.model.id.clone(),
                row.model.efforts.join(" "),
            ]
        });
        Table(rows.collect()).fmt(formatter)
    }
}

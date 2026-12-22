//! ork setup: install, check or remove the hook in every harness on this machine.

use std::fmt;
use std::path::{Path, PathBuf};

use ork_gate::Gate;
use ork_harness::{Installation, Obstacle, Places, State};
use serde::Serialize;

use crate::commands::home;
use crate::environment::Environment;
use crate::error::Error;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Task {
    Install,
    Check,
    Remove,
}

#[derive(Serialize)]
pub(crate) struct Report {
    harnesses: Vec<Row>,
    /// False when something went wrong, or when a check found a hook that does not work.
    #[serde(skip)]
    pub(crate) is_good: bool,
}

/// One home of a harness, as it is now.
#[derive(Serialize)]
struct Row {
    harness: &'static str,
    home: PathBuf,
    hook: Option<State>,
    changed: bool,
    problem: Option<String>,
}

pub(crate) fn run(task: Task, environment: &Environment) -> Result<Report, Error> {
    let program = match environment.installed_as() {
        Some(program) => program,
        None if task == Task::Remove => PathBuf::from(&environment.program),
        None => return Err(Error::NotOnPath(environment.program.clone())),
    };
    let installations = Installation::all(&Places {
        user_home: environment.user_home.as_deref(),
        claude_home: environment.claude_home.as_deref(),
        codex_home: environment.codex_home.as_deref(),
    });
    if installations.is_empty() {
        return Err(Error::NoHarness);
    }
    if task == Task::Install {
        // A sandbox that keeps an agent from creating the lock still lets it use one.
        let gate = Gate::new(home(environment)?.root());
        gate.prepare().map_err(Error::Gate)?;
    }
    let codex = environment.find("codex");
    let harnesses: Vec<_> = installations
        .iter()
        .map(|installation| handle(task, installation, &program, codex.as_deref()))
        .collect();
    let is_good = harnesses.iter().all(|row| match task {
        Task::Check => row.hook == Some(State::Installed) && row.problem.is_none(),
        Task::Install | Task::Remove => row.hook.is_some(),
    });
    Ok(Report { harnesses, is_good })
}

fn handle(task: Task, installation: &Installation, program: &Path, codex: Option<&Path>) -> Row {
    let command = installation.command(program);
    let outcome = match task {
        Task::Install => installation
            .install(&command)
            .map(|changed| (State::Installed, changed)),
        Task::Check => installation.state(&command).map(|state| (state, false)),
        Task::Remove => installation
            .remove(&command)
            .map(|changed| (State::Missing, changed)),
    };
    let (hook, changed, problem) = match outcome {
        Err(error) => (None, false, Some(error.to_string())),
        Ok((State::Installed, changed)) => {
            let obstacle = installation.obstacle(&command, codex);
            let problem = obstacle.map(|obstacle| explain(obstacle).to_owned());
            (Some(State::Installed), changed, problem)
        }
        Ok((state, changed)) => (Some(state), changed, None),
    };
    Row {
        harness: installation.harness.name(),
        home: installation.home.clone(),
        hook,
        changed,
        problem,
    }
}

fn explain(obstacle: Obstacle) -> &'static str {
    match obstacle {
        Obstacle::Untrusted => "Codex does not run it until you trust it, under /hooks in Codex",
        Obstacle::Off => "it does not run, because hooks are switched off there",
        Obstacle::Unknown => "Codex could not be asked whether it runs it",
    }
}

impl fmt::Display for Report {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let homes = self
            .harnesses
            .iter()
            .map(|row| row.home.display().to_string());
        let homes: Vec<_> = homes.collect();
        let width = homes.iter().map(String::len).max().unwrap_or_default();
        for (index, (row, home)) in self.harnesses.iter().zip(&homes).enumerate() {
            let line_break = if index == 0 { "" } else { "\n" };
            let state = match (row.hook, row.changed) {
                (Some(State::Installed), _) => "installed",
                (Some(State::Outdated), _) => "out of date",
                (Some(State::Missing), true) => "removed",
                (Some(State::Missing), false) => "not installed",
                (None, _) => "failed",
            };
            write!(
                formatter,
                "{line_break}{:<11}  {home:<width$}  {state}",
                row.harness
            )?;
            if let Some(problem) = &row.problem {
                write!(formatter, ": {problem}")?;
            }
        }
        Ok(())
    }
}

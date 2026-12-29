//! ork setup: install, check or remove what every harness on this machine needs to work with ork.

mod runtime;

use std::fmt;
use std::path::PathBuf;

use ork_gate::Gate;
use ork_harness::{Installation, Obstacle, Part, Programs, State, Task};
use serde::Serialize;

use crate::commands::home;
use crate::environment::Environment;
use crate::error::Error;
use crate::table::Table;

#[derive(Serialize)]
pub(crate) struct Report {
    parts: Vec<Row>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    stale_servers: Vec<runtime::Server>,
    /// False when something went wrong, or when a check found a part that does not work.
    #[serde(skip)]
    pub(crate) is_good: bool,
}

/// One part of ork in one home of a harness, as it is now.
#[derive(Serialize)]
struct Row {
    harness: &'static str,
    home: PathBuf,
    part: &'static str,
    state: Option<State>,
    changed: bool,
    problem: Option<String>,
}

pub(crate) fn run(task: Task, environment: &Environment) -> Result<Report, Error> {
    let program = match environment.installed_as() {
        Some(program) => program,
        None if task == Task::Check => environment
            .find(&environment.program)
            .ok_or_else(|| Error::NotOnPath(environment.program.clone()))?,
        None if task == Task::Remove => PathBuf::from(&environment.program),
        None => return Err(Error::NotOnPath(environment.program.clone())),
    };
    let installations = Installation::all(&environment.places());
    if installations.is_empty() {
        return Err(Error::NoHarness);
    }
    if task == Task::Install {
        // A sandbox that keeps an agent from creating the lock still lets it use one.
        let gate = Gate::new(home(environment)?.root());
        gate.prepare().map_err(Error::Gate)?;
    }
    let codex = environment.find("codex");
    let programs = Programs {
        ork: &program,
        variables: &[ork_home::VARIABLE, ork_delegation::VARIABLE],
        codex: codex.as_deref(),
        opencode_disabled: environment.opencode_disabled(),
    };
    let parts: Vec<_> = installations
        .iter()
        .flat_map(|installation| {
            installation
                .harness
                .parts()
                .iter()
                .map(|&part| handle(task, installation, part, programs))
        })
        .collect();
    let is_good = parts.iter().all(|row| match task {
        _ if row.state == Some(State::Disabled) => true,
        Task::Check => row.state == Some(State::Installed) && row.problem.is_none(),
        Task::Install => row.state == Some(State::Installed),
        Task::Remove => row.state == Some(State::Missing) && row.problem.is_none(),
    });
    let stale_servers = if task == Task::Check {
        runtime::stale(environment, &program).unwrap_or_default()
    } else {
        Vec::new()
    };
    Ok(Report {
        parts,
        stale_servers,
        is_good,
    })
}

fn handle(task: Task, installation: &Installation, part: Part, programs: Programs<'_>) -> Row {
    let (state, changed, problem) = match installation.handle(task, part, programs) {
        Ok(outcome) => {
            let problem = outcome
                .obstacle
                .map(|obstacle| explain(obstacle).to_owned());
            (Some(outcome.state), outcome.has_changed, problem)
        }
        Err(error) => (None, false, Some(error.to_string())),
    };
    Row {
        harness: installation.harness.name(),
        home: installation.home.clone(),
        part: part.name(),
        state,
        changed,
        problem,
    }
}

fn explain(obstacle: Obstacle) -> &'static str {
    match obstacle {
        Obstacle::Untrusted => {
            "Codex does not run a hook until you trust it, under /hooks in Codex"
        }
        Obstacle::Off => "but switched off there, so it does nothing",
        Obstacle::Unknown => "Codex could not be asked whether it runs them",
        Obstacle::ForeignServer => "another server uses the name `ork` and was left alone",
        Obstacle::ForeignPlugin => "another plugin uses the name `ork` and was left alone",
        Obstacle::ForeignHooks => "another hook file uses the name `ork` and was left alone",
    }
}

impl fmt::Display for Report {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rows = self.parts.iter().map(|row| {
            let state = match (row.state, row.changed) {
                (Some(State::Installed), _) => "installed",
                (Some(State::Disabled), _) => "disabled",
                (Some(State::Outdated), _) => "out of date",
                (Some(State::Missing), true) => "removed",
                (Some(State::Missing), false) => "not installed",
                (None, _) => "failed",
            };
            let problem = row.problem.as_ref().map(|problem| format!(": {problem}"));
            [
                row.harness.to_owned(),
                row.home.display().to_string(),
                row.part.to_owned(),
                state.to_owned() + &problem.unwrap_or_default(),
            ]
        });
        Table(rows.collect()).fmt(formatter)?;
        if !self.stale_servers.is_empty() {
            write!(
                formatter,
                "\nThese MCP servers still run an older copy of ork. Reconnect them when idle."
            )?;
            for server in &self.stale_servers {
                write!(formatter, "\n  {} (PID {})", server.harness, server.pid)?;
            }
        }
        Ok(())
    }
}

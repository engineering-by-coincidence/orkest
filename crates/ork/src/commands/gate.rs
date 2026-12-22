//! ork gate: run a heavy command when no other one is running.

use std::ffi::OsString;
use std::os::unix::process::ExitStatusExt;
use std::process::{ExitCode, ExitStatus};
use std::time::{Duration, Instant};

use ork_gate::{Gate, Holder, Kind, Turn};

use crate::commands::home;
use crate::environment::{Environment, GATE_HELD};
use crate::error::Error;
use crate::output;

/// A shorter wait is not worth a line.
const NOTABLE_WAIT: Duration = Duration::from_secs(1);

pub(crate) fn run(command: &[OsString], environment: &Environment) -> Result<ExitCode, Error> {
    let words: Vec<_> = command
        .iter()
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    if ork_gate::kind(&words) == Kind::Other {
        // Whoever lets an agent use the gate has not let it run just anything.
        return Err(Error::NotACheck(line(command)));
    }
    if environment.gate_held {
        // Part of a command that is already inside. Waiting for itself would never end.
        return execute(command, None);
    }
    let gate = Gate::new(home(environment)?.root());
    let turn = enter(&gate, command, environment);
    let log = turn.as_ref().and_then(|_| gate.log().ok());
    let code = execute(command, log.as_ref())?;
    if let Some(log) = log {
        output::note(&format!(
            "gate: the full output is in {}",
            log.path.display()
        ));
    }
    Ok(code)
}

/// Takes a turn. When the gate itself is broken the command runs without one: that costs speed,
/// where refusing would stop the agent's work.
fn enter(gate: &Gate, command: &[OsString], environment: &Environment) -> Option<Turn> {
    let holder = Holder {
        pid: std::process::id(),
        command: line(command),
        directory: environment.directory.clone().unwrap_or_default(),
    };
    let started = Instant::now();
    let turn = gate.enter(&holder, |inside| output::note(&waiting(inside)));
    if started.elapsed() >= NOTABLE_WAIT {
        output::note(&format!("gate: in after {}s", started.elapsed().as_secs()));
    }
    turn.inspect_err(|error| {
        output::note(&format!("gate: running without a turn: {error}"));
    })
    .ok()
}

fn waiting(inside: Option<Holder>) -> String {
    inside.map_or_else(
        || "gate: waiting for another command".to_owned(),
        |holder| {
            format!(
                "gate: waiting for \"{}\" in {} (process {})",
                holder.command,
                holder.directory.display(),
                holder.pid
            )
        },
    )
}

fn execute(command: &[OsString], log: Option<&ork_gate::Log>) -> Result<ExitCode, Error> {
    let status = ork_gate::run(command, (GATE_HELD, "1"), log, output::streams())
        .map_err(|error| Error::Run(line(command), error))?;
    Ok(exit_code(status))
}

/// The command's own code, or what a shell reports for one that a signal ended.
fn exit_code(status: ExitStatus) -> ExitCode {
    let code = status
        .code()
        .or_else(|| status.signal().map(|signal| 128 + signal));
    code.and_then(|code| u8::try_from(code).ok())
        .map_or(ExitCode::FAILURE, ExitCode::from)
}

fn line(command: &[OsString]) -> String {
    let words: Vec<_> = command.iter().map(|word| word.to_string_lossy()).collect();
    words.join(" ")
}

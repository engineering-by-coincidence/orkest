//! ork gate: schedule a build, test or check.

use std::ffi::OsString;
use std::os::unix::process::ExitStatusExt;
use std::process::{ExitCode, ExitStatus};
use std::time::{Duration, Instant};

use ork_gate::{Gate, Holder, Kind, Log, Turn};

use crate::cli::GateOptions;
use crate::commands::home;
use crate::environment::{Environment, GATE_HELD};
use crate::error::Error;
use crate::output;

/// A shorter wait is not worth a line.
const NOTABLE_WAIT: Duration = Duration::from_secs(1);

pub(crate) fn run(
    options: &GateOptions,
    format: output::Format,
    environment: &Environment,
) -> Result<ExitCode, Error> {
    if options.stats {
        let gate = Gate::new(home(environment)?.root());
        let stats = gate
            .stats(crate::environment::now().as_secs())
            .map_err(Error::Look)?;
        output::emit(&stats, format)?;
        return Ok(ExitCode::SUCCESS);
    }
    let command = &options.command;
    let words: Vec<_> = command
        .iter()
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    if ork_gate::kind(&words) == Kind::Other {
        // Whoever lets an agent use the gate has not let it run just anything.
        return Err(Error::NotACheck {
            command: line(command),
            task: ork_gate::unexpected_task(&words),
        });
    }
    let gate = Gate::new(home(environment)?.root());
    if let Some(holder) = holder(&gate, environment) {
        // Waiting for itself would never end.
        return execute(command, holder, None, None);
    }
    let policy = if options.exclusive || environment.shared_resource.is_some() {
        ork_gate::Policy::Exclusive
    } else {
        ork_gate::Policy::for_command(&words)
    };
    let turn = enter(&gate, &words, policy, environment);
    let log = turn.as_ref().and_then(|_| gate.log().ok());
    let code = execute(command, std::process::id(), turn, log.as_ref())?;
    if let Some(log) = log {
        output::note(&format!(
            "gate: the full output is in {}",
            log.path.display()
        ));
    }
    Ok(code)
}

/// The process that holds the gate for this one, if this is part of a command that is inside. The
/// variable alone means nothing: something that a command has left in the background keeps it.
fn holder(gate: &Gate, environment: &Environment) -> Option<u32> {
    let process = environment.gate_held?;
    gate.holds(process).then_some(process)
}

/// Takes a turn. When the gate itself is broken the command runs without one: that costs speed,
/// where refusing would stop the agent's work.
fn enter(
    gate: &Gate,
    words: &[String],
    policy: ork_gate::Policy,
    environment: &Environment,
) -> Option<Turn> {
    let holder = Holder {
        pid: std::process::id(),
        command: ork_gate::summary(words),
        directory: environment.directory.clone().unwrap_or_default(),
    };
    let started = Instant::now();
    let turn = gate.enter(
        &holder,
        policy,
        ork_sessions::worktree,
        ork_gate::Sample::take,
        |inside| output::note(&waiting(inside)),
    );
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
        |holder| format!("gate: waiting for {holder}"),
    )
}

fn execute(
    command: &[OsString],
    holder: u32,
    turn: Option<Turn>,
    log: Option<&Log>,
) -> Result<ExitCode, Error> {
    let holder = holder.to_string();
    let status = ork_gate::run(command, (GATE_HELD, &holder), turn, log, output::streams())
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

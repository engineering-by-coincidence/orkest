//! ork gate: schedule a build, test or check.

mod handoff;
mod witness;

use std::ffi::OsString;
use std::fmt;
use std::os::unix::process::ExitStatusExt;
use std::process::{ExitCode, ExitStatus};
use std::time::{Duration, Instant};

use ork_delegation::Step;
use ork_gate::{Gate, Holder, Kind, Log, Plan, Policy, Turn};

use self::witness::Witness;
use crate::cli::GateOptions;
use crate::commands::home;
use crate::environment::{Environment, GATE_HELD};
use crate::error::Error;
use crate::output;

/// A shorter wait is not worth a line.
const NOTABLE_WAIT: Duration = Duration::from_secs(1);

pub(super) fn note_prompt(home: &ork_home::Home, session: &ork_sessions::Session) {
    let gate = Gate::new(home.root());
    if matches!(gate.quiet(), Ok(Some(ork_gate::Quiet::Paused { .. }))) {
        let _ = gate.observe(handoff::point(session));
    }
}

pub(crate) fn run(
    options: &GateOptions,
    format: output::Format,
    environment: &Environment,
) -> Result<ExitCode, Error> {
    let home = home(environment)?;
    let gate = Gate::new(home.root());
    if options.stats {
        let stats = gate
            .stats(crate::environment::now().as_secs())
            .map_err(Error::Look)?;
        output::emit(&stats, format)?;
        return Ok(ExitCode::SUCCESS);
    }
    if options.command.is_empty() {
        return handoff::run(&gate, options, format, environment);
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
    let plan = plan(options, &words, environment);
    if let Some(holder) = holder(&gate, environment) {
        // An existing job may still need a nested check to finish draining.
        if !matches!(plan, Plan::Normal(_)) {
            return Ok(deferred("request the benchmark on the outermost command"));
        }
        return execute(command, holder, None, None).map(exit_code);
    }
    let witness = Witness::new(&home, &words, environment);
    let defer = |reason: &dyn fmt::Display| {
        witness.saw(Step::Deferred);
        Ok(deferred(reason))
    };
    if let Err(error) = plan.check(&gate) {
        return defer(&error);
    }
    let _priority = if plan == Plan::Urgent {
        let Ok(priority) = gate.urgent() else {
            return defer(&"cannot reserve the next turn for this benchmark");
        };
        Some(priority)
    } else {
        None
    };
    if !matches!(plan, Plan::Normal(_)) {
        output::note("gate: waiting up to 30s for exclusive access and 3 quiet seconds");
    }
    let queued = || witness.saw(Step::Queued);
    let turn = match enter(
        &gate,
        &words,
        (plan, options.exclusive),
        environment,
        queued,
    ) {
        Ok(turn) => Some(turn),
        Err(error)
            if error.kind() == std::io::ErrorKind::WouldBlock
                || !matches!(plan, Plan::Normal(_)) =>
        {
            return defer(&error);
        }
        Err(error) => {
            output::note(&format!("gate: running without a turn: {error}"));
            None
        }
    };
    let log = turn.as_ref().and_then(|_| gate.log().ok());
    if let Err(error) = plan.check(&gate) {
        return defer(&error);
    }
    run_inside(command, turn, log.as_ref(), &witness)
}

/// Runs a command whose turn has come.
fn run_inside(
    command: &[OsString],
    turn: Option<Turn>,
    log: Option<&Log>,
    witness: &Witness,
) -> Result<ExitCode, Error> {
    witness.saw(Step::Started);
    let status = execute(command, std::process::id(), turn, log);
    let has_passed = status.as_ref().is_ok_and(ExitStatus::success);
    witness.saw(if has_passed {
        Step::Passed
    } else {
        Step::Failed
    });
    let status = status?;
    if let Some(log) = log {
        output::note(&format!(
            "gate: the full output is in {}",
            log.path.display()
        ));
    }
    Ok(exit_code(status))
}

fn plan(options: &GateOptions, words: &[String], environment: &Environment) -> Plan {
    if options.urgent {
        Plan::Urgent
    } else if options.benchmark
        || matches!(
            ork_gate::summary(words).as_str(),
            "cargo bench" | "vitest bench"
        )
    {
        Plan::Benchmark
    } else if options.exclusive || environment.shared_resource.is_some() {
        Plan::Normal(Policy::Exclusive)
    } else {
        Plan::Normal(Policy::in_directory(
            words,
            environment.directory.as_deref(),
        ))
    }
}

pub(super) fn deferred(reason: impl fmt::Display) -> ExitCode {
    output::note(&format!(
        "gate: deferred: {reason}. Command did not run. Retry later."
    ));
    ExitCode::from(75)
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
    (plan, explicit): (Plan, bool),
    environment: &Environment,
    queued: impl FnOnce(),
) -> std::io::Result<Turn> {
    let holder = Holder {
        harness: match environment.callers.as_slice() {
            [one]
                if one.harness == ork_harness::Harness::OpenCode
                    || !environment.called_by_opencode() =>
            {
                Some(one.harness.name().to_owned())
            }
            _ => None,
        },
        exclusion: plan.exclusion(words, explicit, environment.shared_resource.is_some()),
        pid: std::process::id(),
        command: ork_gate::summary(words),
        directory: environment.directory.clone().unwrap_or_default(),
    };
    let started = Instant::now();
    let turn = gate.enter(
        &holder,
        plan,
        ork_sessions::worktree,
        ork_gate::Sample::take,
        |inside| {
            output::note(&waiting(inside));
            queued();
        },
    );
    if turn.is_ok() && started.elapsed() >= NOTABLE_WAIT {
        output::note(&format!("gate: in after {}s", started.elapsed().as_secs()));
    }
    turn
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
) -> Result<ExitStatus, Error> {
    let holder = holder.to_string();
    ork_gate::run(command, (GATE_HELD, &holder), turn, log, output::streams())
        .map_err(|error| Error::Run(line(command), error))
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

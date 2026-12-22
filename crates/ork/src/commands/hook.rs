//! ork hook: answer a harness that is about to run a shell command.

use std::io;

use ork_harness::Harness;
use serde_json::Value;

use crate::environment::Environment;
use crate::error::Error;

/// Reads one event from standard input. No answer means that the harness carries on.
pub(crate) fn run(harness: Harness, environment: &Environment) -> Result<Option<Value>, Error> {
    let line = harness
        .shell_command(io::stdin().lock())
        .map_err(Error::Event)?;
    let program = &environment.program;
    let heavy = line.and_then(|line| ork_gate::heavy(&line, program));
    Ok(heavy.map(|command| harness.refusal(&reason(&command, program))))
}

fn reason(command: &str, program: &str) -> String {
    format!(
        "This is a heavy command, and other agents share this machine. To check a change, test or \
         lint only the files it touches. If you need the whole run, put `{program} gate --` right in \
         front of the command, and it waits for its turn: `{program} gate -- {command}`"
    )
}

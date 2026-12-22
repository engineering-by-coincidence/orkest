//! ork hook: answer a harness that is about to run a shell command.

use std::io;

use ork_gate::Gate;
use ork_harness::Harness;
use serde_json::Value;

use crate::commands::home;
use crate::environment::Environment;
use crate::error::Error;

/// Reads one event from standard input. No answer means that the harness carries on.
pub(crate) fn run(harness: Harness, environment: &Environment) -> Result<Option<Value>, Error> {
    let line = harness
        .shell_command(io::stdin().lock())
        .map_err(Error::Event)?;
    let Some(line) = line else {
        return Ok(None);
    };
    prepare_gate(environment);
    let program = &environment.program;
    let heavy = ork_gate::heavy(&line, program);
    Ok(heavy.map(|command| harness.refusal(&reason(&command, program))))
}

/// The command may need the gate in a sandbox where it cannot create the lock. `ork setup` did, in
/// a directory that people clear now and then. If this fails, the gate itself says so.
fn prepare_gate(environment: &Environment) {
    if let Ok(home) = home(environment) {
        let _ = Gate::new(home.root()).prepare();
    }
}

fn reason(command: &str, program: &str) -> String {
    format!(
        "This is a heavy command, and other agents share this machine. To check a change, test or \
         lint only the files it touches. If you need the whole run, put `{program} gate --` right in \
         front of the command, and it waits for its turn: `{program} gate -- {command}`"
    )
}

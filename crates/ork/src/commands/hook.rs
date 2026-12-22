//! ork hook: answer a harness that is about to do something.
//!
//! What each harness sends, and which answers it understands, is in docs/harnesses.

use std::io;

use serde::{Deserialize, Serialize};

use crate::environment::Environment;
use crate::error::Error;

const BEFORE_TOOL: &str = "PreToolUse";
const SHELL_TOOL: &str = "Bash";

#[derive(Deserialize)]
struct Event {
    hook_event_name: String,
    #[serde(default)]
    tool_name: String,
    #[serde(default)]
    tool_input: ToolInput,
}

#[derive(Default, Deserialize)]
struct ToolInput {
    command: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Answer {
    hook_specific_output: Decision,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Decision {
    hook_event_name: &'static str,
    #[serde(rename = "permissionDecision")]
    verdict: &'static str,
    #[serde(rename = "permissionDecisionReason")]
    reason: String,
}

/// Reads one event from standard input. No answer means that the harness carries on.
pub(crate) fn run(environment: &Environment) -> Result<Option<Answer>, Error> {
    let event: Event = serde_json::from_reader(io::stdin().lock()).map_err(Error::Event)?;
    if event.hook_event_name != BEFORE_TOOL || event.tool_name != SHELL_TOOL {
        return Ok(None);
    }
    let heavy = event
        .tool_input
        .command
        .as_deref()
        .and_then(|line| ork_gate::heavy(line, &environment.program));
    Ok(heavy.map(|command| refusal(&command, &environment.program)))
}

fn refusal(command: &str, program: &str) -> Answer {
    let reason = format!(
        "This is a heavy command, and other agents share this machine. To check a change, test or \
         lint only the files it touches. If you need the whole run, put `{program} gate --` right in \
         front of the command, and it waits for its turn: `{program} gate -- {command}`"
    );
    Answer {
        hook_specific_output: Decision {
            hook_event_name: BEFORE_TOOL,
            verdict: "deny",
            reason,
        },
    }
}

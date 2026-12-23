//! How a CLI is started for one turn without a person.

use std::process::Command;

use serde_json::json;

use crate::worker::{Launcher, Worker};

/// What the agent of `opencode` may do. The one for plans alone could be allowed to write by its user.
const OPENCODE: &str = r#"{"permission":{"*":"deny","read":"allow","grep":"allow","glob":"allow","list":"allow"},"mcp":{},"share":"disabled","autoupdate":false}"#;

/// What the agent of `agy` may not do. Such rules win over what its user allows, and unlike a refusal
/// of the mode for plans they do not end the turn.
const ANTIGRAVITY: &str =
    r#"{"permissions":{"deny":["write_file(*)","command(*)","execute_url(*)","mcp(*)"]}}"#;

/// One question to a worker, which can only read.
#[derive(Clone, Copy, Debug)]
pub struct Turn<'a> {
    pub model: &'a str,
    pub effort: Option<&'a str>,
    /// The session of an earlier turn that this one goes on with.
    pub session: Option<&'a str>,
    pub text: &'a str,
}

impl Launcher {
    /// The command for a turn and what it reads on its standard input. Nobody has tested how Kiro does
    /// this, so there is none for it.
    pub fn turn(&self, turn: &Turn<'_>) -> Option<(Command, String)> {
        let mut command = self.command();
        let mut input = turn.text.to_owned();
        match self.worker {
            Worker::ClaudeCode => claude_code(&mut command, turn),
            Worker::Codex => codex(&mut command, turn),
            Worker::Antigravity => {
                antigravity(&mut command, turn);
                let message = json!({ "event": "user", "message": { "content": turn.text } });
                input = format!("{message}\n");
            }
            Worker::OpenCode => opencode(&mut command, turn),
            Worker::Kiro => return None,
        }
        Some((command, input))
    }
}

fn claude_code(command: &mut Command, turn: &Turn<'_>) {
    command.args([
        "-p", "--output-format", "stream-json", "--verbose", "--strict-mcp-config", "--tools",
        "Read,Grep,Glob", "--permission-mode", "dontAsk", "--model", turn.model,
    ]);
    add(command, "--effort", turn.effort);
    add(command, "--resume", turn.session);
}

/// The settings go in one by one, because a session that is resumed takes no options for them.
fn codex(command: &mut Command, turn: &Turn<'_>) {
    command.arg("exec");
    if let Some(session) = turn.session {
        command.args(["resume", session]);
    }
    command.args([
        "--json", "--skip-git-repo-check", "--ignore-user-config", "--disable", "apps",
        "--disable", "plugins", "-c", r#"sandbox_mode="read-only""#, "-c",
        r#"approval_policy="never""#, "--model", turn.model,
    ]);
    if let Some(effort) = turn.effort {
        command.args(["-c", &format!("model_reasoning_effort=\"{effort}\"")]);
    }
    command.arg("-");
}

fn antigravity(command: &mut Command, turn: &Turn<'_>) {
    command.args([
        "--print=", "--input-format", "stream-json", "--output-format", "stream-json", "--mode",
        "plan", "--settings", ANTIGRAVITY, "--model", turn.model,
    ]);
    add(command, "--effort", turn.effort);
    add(command, "--conversation", turn.session);
}

fn opencode(command: &mut Command, turn: &Turn<'_>) {
    let effort = turn.effort.map(|effort| format!("#{effort}"));
    let model = turn.model.to_owned() + &effort.unwrap_or_default();
    command
        .args([
            "run", "--standalone", "--format", "json", "--agent", "plan", "--model", &model,
        ])
        .env("OPENCODE_CONFIG_CONTENT", OPENCODE)
        .env("OPENCODE_DISABLE_PROJECT_CONFIG", "1");
    add(command, "--session", turn.session);
}

/// Adds an option that has a value.
fn add(command: &mut Command, option: &str, value: Option<&str>) {
    if let Some(value) = value {
        command.args([option, value]);
    }
}

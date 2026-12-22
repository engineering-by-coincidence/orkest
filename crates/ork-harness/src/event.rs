//! What a harness sends before it runs a shell command, and how to refuse that.

use std::io::Read;

use serde_json::{Value, json};

use crate::Harness;

/// The event before a tool call. Every harness so far has the same name for it.
pub(crate) const BEFORE_TOOL: &str = "PreToolUse";

impl Harness {
    /// The tool that runs shell commands.
    pub(crate) fn shell_tool(self) -> &'static str {
        match self {
            Self::ClaudeCode | Self::Codex => "Bash",
            Self::Antigravity => "run_command",
        }
    }

    /// The shell command that is about to run, or nothing when the event is about something else.
    pub fn shell_command(self, event: impl Read) -> serde_json::Result<Option<String>> {
        let event: Value = serde_json::from_reader(event)?;
        let (name, tool, command) = match self {
            Self::ClaudeCode | Self::Codex => {
                ("/hook_event_name", "/tool_name", "/tool_input/command")
            }
            Self::Antigravity => (
                "/hookEventName", "/toolCall/name", "/toolCall/args/CommandLine",
            ),
        };
        let text = |pointer| event.pointer(pointer).and_then(Value::as_str);
        let is_shell = text(name) == Some(BEFORE_TOOL) && text(tool) == Some(self.shell_tool());
        Ok(text(command).filter(|_| is_shell).map(str::to_owned))
    }

    /// The answer that keeps the command from running and tells the agent why.
    pub fn refusal(self, reason: &str) -> Value {
        match self {
            Self::ClaudeCode | Self::Codex => json!({
                "hookSpecificOutput": {
                    "hookEventName": BEFORE_TOOL,
                    "permissionDecision": "deny",
                    "permissionDecisionReason": reason,
                },
            }),
            Self::Antigravity => json!({ "decision": "deny", "reason": reason }),
        }
    }
}

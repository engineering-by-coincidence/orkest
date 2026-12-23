//! What a harness tells ork, and how ork answers.

use std::io::Read;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::Harness;

/// The event before a tool call. Every harness so far has the same name for it.
pub(crate) const BEFORE_TOOL: &str = "PreToolUse";

/// What an event means to ork.
pub enum Event {
    /// A shell command is about to run.
    Command(String),
    /// A session starts, works, waits or ends.
    Session(SessionEvent),
    /// Nothing.
    Other,
}

pub struct SessionEvent {
    pub id: String,
    pub phase: Phase,
    pub directory: PathBuf,
    /// Not every event names it.
    pub model: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    /// The agent is about to read a prompt, or what came of its last step.
    Prompt,
    /// The agent has nothing more to say, but a sub-agent of it may still work.
    Stop {
        has_sub_agent: bool,
    },
    /// The session was opened, or its turn was broken off.
    Idle,
    Ended,
}

impl Harness {
    /// The events that ork has to be called for.
    pub(crate) fn events(self) -> &'static [&'static str] {
        match self {
            Self::ClaudeCode => &[
                BEFORE_TOOL, "SessionStart", "UserPromptSubmit", "Stop", "StopFailure",
                "Interrupt", "SessionEnd",
            ],
            Self::Codex => &[
                BEFORE_TOOL, "UserPromptSubmit", "Stop", "Interrupt", "SessionEnd",
            ],
            Self::Antigravity => &[BEFORE_TOOL, "PreInvocation", "Stop"],
        }
    }

    /// The tool that runs shell commands.
    pub(crate) fn shell_tool(self) -> &'static str {
        match self {
            Self::ClaudeCode | Self::Codex => "Bash",
            Self::Antigravity => "run_command",
        }
    }

    /// Reads one event.
    pub fn event(self, input: impl Read) -> serde_json::Result<Event> {
        let event: Value = serde_json::from_reader(input)?;
        let command = self.command(&event).map(Event::Command);
        let meaning = command.or_else(|| self.session(&event).map(Event::Session));
        Ok(meaning.unwrap_or(Event::Other))
    }

    /// The shell command that is about to run.
    fn command(self, event: &Value) -> Option<String> {
        let (name, tool, command) = match self {
            Self::ClaudeCode | Self::Codex => {
                ("/hook_event_name", "/tool_name", "/tool_input/command")
            }
            Self::Antigravity => (
                "/hookEventName", "/toolCall/name", "/toolCall/args/CommandLine",
            ),
        };
        let is_shell = text(event, name)? == BEFORE_TOOL && text(event, tool)? == self.shell_tool();
        text(event, command).filter(|_| is_shell).map(str::to_owned)
    }

    /// What the event says about its session.
    fn session(self, event: &Value) -> Option<SessionEvent> {
        let (name, id, model) = match self {
            Self::ClaudeCode | Self::Codex => ("/hook_event_name", "/session_id", "/model"),
            Self::Antigravity => ("/hookEventName", "/conversationId", "/modelName"),
        };
        let phase = self.phase(text(event, name)?, event)?;
        (!self.is_from_sub_agent(event)).then_some(SessionEvent {
            id: text(event, id)?.to_owned(),
            phase,
            directory: text(event, "/cwd")?.into(),
            model: text(event, model).map(str::to_owned),
        })
    }

    /// What a sub-agent does says nothing about whether its session works or waits.
    fn is_from_sub_agent(self, event: &Value) -> bool {
        match self {
            Self::ClaudeCode | Self::Codex => text(event, "/agent_id").is_some(),
            Self::Antigravity => {
                let root = text(event, "/rootConversationId");
                root.is_some_and(|root| text(event, "/conversationId") != Some(root))
            }
        }
    }

    fn phase(self, name: &str, event: &Value) -> Option<Phase> {
        match (self, name) {
            // Claude Code also sends this when it has made room in the middle of its work.
            (Self::ClaudeCode, "SessionStart") => {
                (text(event, "/source") != Some("compact")).then_some(Phase::Idle)
            }
            (Self::ClaudeCode | Self::Codex, "UserPromptSubmit")
            | (Self::Antigravity, "PreInvocation") => Some(Phase::Prompt),
            (_, "Stop") => Some(Phase::Stop {
                has_sub_agent: self == Self::ClaudeCode && waits_for_sub_agent(event),
            }),
            (Self::ClaudeCode, "StopFailure") | (Self::ClaudeCode | Self::Codex, "Interrupt") => {
                Some(Phase::Idle)
            }
            (Self::ClaudeCode | Self::Codex, "SessionEnd") => Some(Phase::Ended),
            _ => None,
        }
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

    /// The answer to a prompt that lets the agent read a text besides.
    pub fn addition(self, text: &str) -> Value {
        match self {
            Self::ClaudeCode | Self::Codex => json!({
                "hookSpecificOutput": {
                    "hookEventName": "UserPromptSubmit",
                    "additionalContext": text,
                },
            }),
            Self::Antigravity => json!({
                "injectSteps": [{ "systemMessage": { "systemMessage": text } }],
            }),
        }
    }
}

/// The session goes on when the sub-agent is done. A shell command may be a server that never is.
fn waits_for_sub_agent(event: &Value) -> bool {
    let tasks = event.get("background_tasks").and_then(Value::as_array);
    tasks.into_iter().flatten().any(|task| {
        text(task, "/type") == Some("subagent") && text(task, "/status") == Some("running")
    })
}

fn text<'a>(event: &'a Value, pointer: &str) -> Option<&'a str> {
    event.pointer(pointer)?.as_str()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::BEFORE_TOOL;
    use crate::Harness;

    #[test]
    fn every_event_that_calls_ork_means_something() {
        for harness in Harness::ALL {
            let events = harness.events().iter();
            for event in events.filter(|event| **event != BEFORE_TOOL) {
                let phase = harness.phase(event, &json!({}));
                assert!(phase.is_some(), "{harness:?}: {event}");
            }
        }
    }
}

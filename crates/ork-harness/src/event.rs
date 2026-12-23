//! What a harness tells ork, and how ork answers.

use std::io::Read;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::Harness;

/// The event before a tool call. Every harness so far has the same name for it.
pub(crate) const BEFORE_TOOL: &str = "PreToolUse";
const PERMISSION: &str = "PermissionRequest";
const AFTER_TOOL: &str = "PostToolUse";
const PROMPT: &str = "UserPromptSubmit";
const STOP: &str = "Stop";

/// Hooks can make an agent in Claude Code go on this often in a row. What one says after that is lost.
const MOST_STOPS: u32 = 8;

/// What an event means to ork.
pub enum Event {
    /// A shell command is about to run.
    Command(Command),
    /// A session starts, works, waits, asks or ends.
    Session(SessionEvent),
    /// Nothing.
    Other,
}

pub struct Command {
    pub line: String,
    /// The session whose agent can be told something now. None when a sub-agent runs the command, and
    /// in Antigravity, where nobody would read it.
    pub reader: Option<String>,
}

pub struct SessionEvent {
    pub id: String,
    /// Which of its agents this is about. Its own one has the id of the session, a sub-agent another.
    pub agent: String,
    pub phase: Phase,
    pub directory: PathBuf,
    /// Not every event names it.
    pub model: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Opened,
    /// The agent is about to read a prompt, or what came of its last step.
    Prompt,
    /// The agent has asked its user something, and waits for the answer.
    Question,
    /// The agent has come further, so its user has answered if there was a question.
    Step,
    /// The agent has nothing more to say, but a sub-agent of it may still work.
    Stop {
        has_sub_agent: bool,
    },
    /// The turn failed.
    Failed,
    /// Its user has stopped the agent.
    Interrupted,
    Ended,
}

/// When a hook can tell an agent something.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Moment {
    /// With a prompt, or with what came of its last step.
    Prompt,
    /// In the middle of its work, before a shell command.
    Command,
    /// When it has nothing more to say. This makes it go on.
    Stop,
}

impl Harness {
    /// The events that ork has to be called for.
    pub(crate) fn events(self) -> &'static [&'static str] {
        match self {
            Self::ClaudeCode => &[
                BEFORE_TOOL, PERMISSION, AFTER_TOOL, "PostToolUseFailure", "SubagentStop",
                "SessionStart", PROMPT, STOP, "StopFailure", "Interrupt", "SessionEnd",
            ],
            Self::Codex => &[
                BEFORE_TOOL, PERMISSION, AFTER_TOOL, PROMPT, STOP, "Interrupt", "SessionEnd",
            ],
            Self::Antigravity => &[BEFORE_TOOL, "PreInvocation", STOP],
        }
    }

    /// The tools that ork has to be called before, in the form that a hook has them.
    pub(crate) fn matcher(self) -> String {
        let tools = [Some(self.shell_tool()), self.question_tool()];
        let tools: Vec<_> = tools.into_iter().flatten().collect();
        tools.join("|")
    }

    /// The tool that runs shell commands.
    fn shell_tool(self) -> &'static str {
        match self {
            Self::ClaudeCode | Self::Codex => "Bash",
            Self::Antigravity => "run_command",
        }
    }

    /// The tool that asks the user something, if no other event says so.
    fn question_tool(self) -> Option<&'static str> {
        match self {
            Self::ClaudeCode => None,
            Self::Codex => Some("request_user_input"),
            Self::Antigravity => Some("ask_question"),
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
    fn command(self, event: &Value) -> Option<Command> {
        let (name, command) = match self {
            Self::ClaudeCode | Self::Codex => ("/hook_event_name", "/tool_input/command"),
            Self::Antigravity => ("/hookEventName", "/toolCall/args/CommandLine"),
        };
        let is_shell = text(event, name)? == BEFORE_TOOL && self.tool(event)? == self.shell_tool();
        let line = text(event, command).filter(|_| is_shell)?.to_owned();
        let reader = match self {
            Self::ClaudeCode | Self::Codex => text(event, "/session_id"),
            Self::Antigravity => None,
        };
        let reader = reader.filter(|_| self.sub_agent(event).is_none());
        Some(Command {
            line,
            reader: reader.map(str::to_owned),
        })
    }

    /// What the event says about its session.
    fn session(self, event: &Value) -> Option<SessionEvent> {
        let (name, id, model) = match self {
            Self::ClaudeCode | Self::Codex => ("/hook_event_name", "/session_id", "/model"),
            Self::Antigravity => ("/hookEventName", "/conversationId", "/modelName"),
        };
        let id = text(event, id)?;
        let phase = self.phase(text(event, name)?, event)?;
        let sub_agent = self.sub_agent(event);
        (sub_agent.is_none() || self.tells_of_sub_agents(phase)).then_some(SessionEvent {
            id: id.to_owned(),
            agent: sub_agent.unwrap_or(id).to_owned(),
            phase,
            directory: text(event, "/cwd")?.into(),
            model: text(event, model).map(str::to_owned),
        })
    }

    /// The sub-agent that sends the event, if it is one.
    fn sub_agent(self, event: &Value) -> Option<&str> {
        match self {
            Self::ClaudeCode | Self::Codex => text(event, "/agent_id"),
            Self::Antigravity => {
                let id = text(event, "/conversationId");
                id.filter(|_| {
                    text(event, "/rootConversationId").is_some_and(|root| Some(root) != id)
                })
            }
        }
    }

    /// True if this says something about the session when a sub-agent of it sends it. Whether that works
    /// says nothing. A question of it waits for the same user, but in Codex no event says that the user
    /// has refused it, so it would seem to be open for ever.
    fn tells_of_sub_agents(self, phase: Phase) -> bool {
        self == Self::ClaudeCode && matches!(phase, Phase::Question | Phase::Step)
    }

    /// The tool that is called.
    fn tool(self, event: &Value) -> Option<&str> {
        text(
            event,
            match self {
                Self::ClaudeCode | Self::Codex => "/tool_name",
                Self::Antigravity => "/toolCall/name",
            },
        )
    }

    fn phase(self, name: &str, event: &Value) -> Option<Phase> {
        match (self, name) {
            // Claude Code also sends this when it has made room in the middle of its work.
            (Self::ClaudeCode, "SessionStart") => {
                (text(event, "/source") != Some("compact")).then_some(Phase::Opened)
            }
            (Self::ClaudeCode | Self::Codex, PROMPT) | (Self::Antigravity, "PreInvocation") => {
                Some(Phase::Prompt)
            }
            (Self::ClaudeCode | Self::Codex, PERMISSION) => Some(Phase::Question),
            (_, BEFORE_TOOL) => {
                let question = self.question_tool()?;
                (self.tool(event) == Some(question)).then_some(Phase::Question)
            }
            (Self::ClaudeCode | Self::Codex, AFTER_TOOL)
            | (Self::ClaudeCode, "PostToolUseFailure" | "SubagentStop") => Some(Phase::Step),
            (Self::Antigravity, STOP) => Some(end_of_turn(event)),
            (_, STOP) => Some(Phase::Stop {
                has_sub_agent: waits_for_sub_agent(event),
            }),
            (Self::ClaudeCode, "StopFailure") => Some(Phase::Failed),
            (Self::ClaudeCode | Self::Codex, "Interrupt") => Some(Phase::Interrupted),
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

    /// True if a hook can still make an agent go on that was done this often in a row.
    pub fn can_keep_going(self, stops: u32) -> bool {
        self != Self::ClaudeCode || stops <= MOST_STOPS
    }

    /// The answer that tells the agent something.
    pub fn tell(self, moment: Moment, text: &str) -> Value {
        let event = match moment {
            Moment::Prompt => PROMPT,
            Moment::Command => BEFORE_TOOL,
            Moment::Stop => STOP,
        };
        match (self, moment) {
            (Self::Codex, Moment::Stop) => json!({ "decision": "block", "reason": text }),
            (Self::ClaudeCode | Self::Codex, _) => json!({
                "hookSpecificOutput": { "hookEventName": event, "additionalContext": text },
            }),
            (Self::Antigravity, Moment::Stop) => json!({ "decision": "continue", "reason": text }),
            (Self::Antigravity, _) => json!({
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

/// Antigravity sends the same event when the agent is done, when its turn failed or reached a limit,
/// and when the user has cancelled it.
fn end_of_turn(event: &Value) -> Phase {
    match text(event, "/terminationReason") {
        None | Some("NO_TOOL_CALL") => Phase::Stop {
            has_sub_agent: false,
        },
        Some("USER_CANCELED") => Phase::Interrupted,
        Some(_) => Phase::Failed,
    }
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

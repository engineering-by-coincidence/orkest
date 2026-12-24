//! What a harness tells ork, and how ork answers.

use std::io::Read;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::Harness;
use crate::transcript::codex_effort;

/// The event before a tool call. Every harness so far has the same name for it.
pub(crate) const BEFORE_TOOL: &str = "PreToolUse";
const PERMISSION: &str = "PermissionRequest";
const AFTER_TOOL: &str = "PostToolUse";
const START: &str = "SessionStart";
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
    /// What this call says about the session or a sub-agent of it, if it names one.
    pub session: Option<SessionEvent>,
}

pub struct SessionEvent {
    pub id: String,
    /// Which of its agents this is about. Its own one has the id of the session, a sub-agent another.
    pub agent: String,
    /// What kind of sub-agent it is, if the event says so.
    pub agent_kind: Option<String>,
    pub phase: Phase,
    pub directory: PathBuf,
    /// Not every event names it.
    pub model: Option<String>,
    pub effort: Effort,
    /// False for an event from a shared server rather than the session's window.
    pub from_window: bool,
    /// Whether a first prompt from a shared server may wait briefly for its window.
    pub wait_for_window: bool,
}

/// What an event says about the effort of its session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Effort {
    /// The event does not say, so what was known stays.
    Unchanged,
    /// The default effort, whose name is not known.
    Default,
    Named(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Phase {
    Opened {
        is_clear: bool,
        needs_title: bool,
    },
    /// The harness has compacted the conversation in the middle of a session.
    Compacted,
    /// The agent is about to read a prompt, or what came of its last step.
    Prompt,
    /// The agent has asked its user something, and waits for the answer.
    Question,
    /// The agent has come further, so its user has answered if there was a question.
    Step,
    /// A sub-agent has begun to work.
    SubagentStart,
    /// A sub-agent has ended.
    SubagentStop,
    /// The agent has nothing more to say, but a sub-agent of it may still work.
    Stop {
        /// The sub-agents that still run, where the harness lists them.
        sub_agents: Option<Vec<String>>,
    },
    /// The turn failed.
    Failed,
    /// Its user has stopped the agent.
    Interrupted,
    Ended {
        is_clear: bool,
    },
}

/// When a hook answers a harness.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Moment {
    /// When a session opens.
    Start,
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
            Self::ClaudeCode | Self::OpenCode => &[
                BEFORE_TOOL, PERMISSION, AFTER_TOOL, "PostToolUseFailure", "SubagentStart",
                "SubagentStop", START, PROMPT, STOP, "StopFailure", "Interrupt", "SessionEnd",
            ],
            Self::Codex => &[
                BEFORE_TOOL, PERMISSION, AFTER_TOOL, "SubagentStart", "SubagentStop", START,
                PROMPT, STOP, "Interrupt", "SessionEnd",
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
            Self::ClaudeCode | Self::Codex | Self::OpenCode => "Bash",
            Self::Antigravity => "run_command",
        }
    }

    /// The tool that asks the user something, if no other event says so.
    fn question_tool(self) -> Option<&'static str> {
        match self {
            Self::ClaudeCode | Self::OpenCode => None,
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
            Self::ClaudeCode | Self::Codex | Self::OpenCode => {
                ("/hook_event_name", "/tool_input/command")
            }
            Self::Antigravity => ("/hookEventName", "/toolCall/args/CommandLine"),
        };
        let event_name = text(event, name)?;
        let is_shell = event_name == BEFORE_TOOL && self.tool(event)? == self.shell_tool();
        let line = text(event, command).filter(|_| is_shell)?.to_owned();
        let id = self.session_id(event);
        let sub_agent = id.and_then(|id| self.sub_agent(id, event));
        let reader = match self {
            Self::ClaudeCode | Self::Codex | Self::OpenCode => id.filter(|_| sub_agent.is_none()),
            Self::Antigravity => None,
        };
        Some(Command {
            line,
            reader: reader.map(str::to_owned),
            session: self.session_at(event_name, Phase::Step, event),
        })
    }

    /// What the event says about its session.
    fn session(self, event: &Value) -> Option<SessionEvent> {
        let name = match self {
            Self::ClaudeCode | Self::Codex | Self::OpenCode => "/hook_event_name",
            Self::Antigravity => "/hookEventName",
        };
        let event_name = text(event, name)?;
        let phase = self.phase(event_name, event)?;
        self.session_at(event_name, phase, event)
    }

    fn session_at(self, event_name: &str, phase: Phase, event: &Value) -> Option<SessionEvent> {
        let id = self.session_id(event)?;
        let sub_agent = self.sub_agent(id, event);
        let model = match self {
            Self::ClaudeCode | Self::Codex | Self::OpenCode => "/model",
            Self::Antigravity => "/modelName",
        };
        let is_own = sub_agent.is_none();
        Some(SessionEvent {
            id: id.to_owned(),
            agent: sub_agent.unwrap_or(id).to_owned(),
            agent_kind: self.agent_kind(event).filter(|_| !is_own),
            phase,
            directory: text(event, "/cwd")?.into(),
            model: non_empty(event, model)
                .filter(|_| is_own)
                .map(str::to_owned),
            effort: if is_own {
                self.effort(event_name, event)
            } else {
                Effort::Unchanged
            },
            from_window: self != Self::OpenCode || text(event, "/side") == Some("window"),
            wait_for_window: event.get("wait_for_window") != Some(&json!(false)),
        })
    }

    /// The id of the session that the event belongs to.
    fn session_id(self, event: &Value) -> Option<&str> {
        match self {
            Self::ClaudeCode | Self::Codex | Self::OpenCode => non_empty(event, "/session_id"),
            Self::Antigravity => non_empty(event, "/rootConversationId")
                .or_else(|| non_empty(event, "/conversationId")),
        }
    }

    /// The sub-agent that sends the event, if it is one.
    fn sub_agent<'a>(self, session_id: &str, event: &'a Value) -> Option<&'a str> {
        let agent = match self {
            Self::ClaudeCode | Self::Codex | Self::OpenCode => non_empty(event, "/agent_id"),
            Self::Antigravity => non_empty(event, "/conversationId"),
        };
        agent.filter(|agent| *agent != session_id)
    }

    fn agent_kind(self, event: &Value) -> Option<String> {
        match self {
            Self::ClaudeCode | Self::Codex | Self::OpenCode => {
                non_empty(event, "/agent_type").map(str::to_owned)
            }
            Self::Antigravity => None,
        }
    }

    fn effort(self, event_name: &str, event: &Value) -> Effort {
        match self {
            Self::ClaudeCode => non_empty(event, "/effort/level")
                .map_or(Effort::Unchanged, |level| Effort::Named(level.to_owned())),
            Self::OpenCode => {
                match non_empty(event, "/effort/level").or_else(|| non_empty(event, "/effort")) {
                    Some("default") => Effort::Default,
                    Some(level) => Effort::Named(level.to_owned()),
                    None => Effort::Unchanged,
                }
            }
            Self::Codex if event_name == PROMPT => non_empty(event, "/transcript_path")
                .and_then(codex_effort)
                .unwrap_or(Effort::Unchanged),
            Self::Codex | Self::Antigravity => Effort::Unchanged,
        }
    }

    /// The tool that is called.
    fn tool(self, event: &Value) -> Option<&str> {
        text(
            event,
            match self {
                Self::ClaudeCode | Self::Codex | Self::OpenCode => "/tool_name",
                Self::Antigravity => "/toolCall/name",
            },
        )
    }

    fn phase(self, name: &str, event: &Value) -> Option<Phase> {
        let is_clear = |field| text(event, field) == Some("clear");
        match (self, name) {
            // Claude Code, Codex and OpenCode send this when they have compacted the conversation.
            (Self::ClaudeCode | Self::Codex | Self::OpenCode, START)
                if text(event, "/source") == Some("compact") =>
            {
                Some(Phase::Compacted)
            }
            (Self::ClaudeCode, START) => {
                let needs_title = non_empty(event, "/session_title").is_none();
                Some(Phase::Opened {
                    is_clear: is_clear("/source"),
                    needs_title,
                })
            }
            (Self::Codex | Self::OpenCode, START) => Some(Phase::Opened {
                is_clear: is_clear("/source"),
                needs_title: false,
            }),
            (Self::ClaudeCode | Self::Codex | Self::OpenCode, PROMPT)
            | (Self::Antigravity, "PreInvocation") => Some(Phase::Prompt),
            (Self::ClaudeCode | Self::Codex | Self::OpenCode, PERMISSION) => Some(Phase::Question),
            (_, BEFORE_TOOL) => {
                if self
                    .question_tool()
                    .is_some_and(|question| self.tool(event) == Some(question))
                {
                    return Some(Phase::Question);
                }
                let id = self.session_id(event)?;
                self.sub_agent(id, event).map(|_| Phase::Step)
            }
            (Self::ClaudeCode | Self::Codex | Self::OpenCode, AFTER_TOOL)
            | (Self::ClaudeCode | Self::OpenCode, "PostToolUseFailure") => Some(Phase::Step),
            (Self::ClaudeCode | Self::Codex | Self::OpenCode, "SubagentStart") => {
                Some(Phase::SubagentStart)
            }
            (Self::ClaudeCode | Self::Codex | Self::OpenCode, "SubagentStop") => {
                Some(Phase::SubagentStop)
            }
            (Self::Antigravity, STOP) => Some(end_of_turn(event)),
            (Self::ClaudeCode, STOP) => Some(Phase::Stop {
                sub_agents: Some(running_sub_agents(event)),
            }),
            (Self::OpenCode, STOP) => Some(Phase::Stop {
                sub_agents: event
                    .get("background_tasks")
                    .is_some()
                    .then(|| running_sub_agents(event)),
            }),
            (Self::Codex, STOP) => Some(Phase::Stop { sub_agents: None }),
            (Self::ClaudeCode | Self::OpenCode, "StopFailure") => Some(Phase::Failed),
            (Self::ClaudeCode | Self::Codex | Self::OpenCode, "Interrupt") => {
                Some(Phase::Interrupted)
            }
            (Self::ClaudeCode | Self::OpenCode, "SessionEnd") => Some(Phase::Ended {
                is_clear: is_clear("/reason"),
            }),
            (Self::Codex, "SessionEnd") => Some(Phase::Ended { is_clear: false }),
            _ => None,
        }
    }

    /// The answer that keeps the command from running and tells the agent why.
    pub fn refusal(self, reason: &str) -> Value {
        match self {
            Self::ClaudeCode | Self::Codex | Self::OpenCode => json!({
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

    /// The answer that tells the agent something, or sets the title of its session.
    pub fn answer(self, moment: Moment, text: Option<&str>, title: Option<&str>) -> Option<Value> {
        let title = title.filter(|_| (self, moment) == (Self::ClaudeCode, Moment::Start));
        if text.is_none() && title.is_none() {
            return None;
        }
        let event = match moment {
            Moment::Start => START,
            Moment::Prompt => PROMPT,
            Moment::Command => BEFORE_TOOL,
            Moment::Stop => STOP,
        };
        Some(match (self, moment, text) {
            (Self::Codex, Moment::Stop, Some(text)) => {
                json!({ "decision": "block", "reason": text })
            }
            (Self::Antigravity, Moment::Stop, Some(text)) => {
                json!({ "decision": "continue", "reason": text })
            }
            (Self::Antigravity, _, Some(text)) => json!({
                "injectSteps": [{ "systemMessage": { "systemMessage": text } }],
            }),
            (Self::ClaudeCode | Self::Codex | Self::OpenCode, _, _) => {
                let mut output = serde_json::Map::new();
                output.insert("hookEventName".to_owned(), json!(event));
                if let Some(text) = text {
                    output.insert("additionalContext".to_owned(), json!(text));
                }
                if let Some(title) = title {
                    output.insert("sessionTitle".to_owned(), json!(title));
                }
                json!({ "hookSpecificOutput": output })
            }
            (Self::Antigravity, _, None) => return None,
        })
    }
}

/// The sub-agents that still run in the background of a Claude Code session. A shell command may be a
/// server that never ends, so it does not count.
fn running_sub_agents(event: &Value) -> Vec<String> {
    let tasks = event.get("background_tasks").and_then(Value::as_array);
    tasks
        .into_iter()
        .flatten()
        .filter(|task| {
            text(task, "/type") == Some("subagent") && text(task, "/status") == Some("running")
        })
        .filter_map(|task| non_empty(task, "/id").map(str::to_owned))
        .collect()
}

/// Antigravity sends the same event when the agent is done, when its turn failed or reached a limit,
/// and when the user has cancelled it.
fn end_of_turn(event: &Value) -> Phase {
    match text(event, "/terminationReason") {
        None | Some("NO_TOOL_CALL") => Phase::Stop { sub_agents: None },
        Some("USER_CANCELED") => Phase::Interrupted,
        Some(_) => Phase::Failed,
    }
}

fn text<'a>(event: &'a Value, pointer: &str) -> Option<&'a str> {
    event.pointer(pointer)?.as_str()
}

fn non_empty<'a>(event: &'a Value, pointer: &str) -> Option<&'a str> {
    text(event, pointer).filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{BEFORE_TOOL, Moment, Phase, START};
    use crate::Harness;

    #[test]
    fn compaction_is_a_phase_of_its_own_in_claude_code_and_codex() {
        let compact = json!({ "source": "compact" });
        for harness in [Harness::ClaudeCode, Harness::Codex] {
            assert_eq!(harness.phase(START, &compact), Some(Phase::Compacted));
        }
    }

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

    #[test]
    fn claude_code_takes_a_title_alone_or_beside_a_text() {
        let alone = Harness::ClaudeCode.answer(Moment::Start, None, Some("strorbel-04"));
        assert_eq!(
            alone,
            Some(json!({
                "hookSpecificOutput": {
                    "hookEventName": "SessionStart",
                    "sessionTitle": "strorbel-04",
                }
            }))
        );
        let both = Harness::ClaudeCode.answer(Moment::Start, Some("hello"), Some("strorbel-04"));
        assert_eq!(
            both,
            Some(json!({
                "hookSpecificOutput": {
                    "hookEventName": "SessionStart",
                    "additionalContext": "hello",
                    "sessionTitle": "strorbel-04",
                }
            }))
        );
        assert_eq!(
            Harness::Codex.answer(Moment::Start, None, Some("strorbel-04")),
            None
        );
    }
}

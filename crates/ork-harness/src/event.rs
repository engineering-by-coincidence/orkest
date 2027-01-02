//! What a harness tells ork, and how ork answers.

mod answer;
#[cfg(test)]
mod tests;

use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

pub use self::answer::{Answer, Moment};
use crate::Harness;

/// The event before a tool call. Every harness so far has the same name for it.
pub(crate) const BEFORE_TOOL: &str = "PreToolUse";
const PERMISSION: &str = "PermissionRequest";
const AFTER_TOOL: &str = "PostToolUse";
const START: &str = "SessionStart";
const PROMPT: &str = "UserPromptSubmit";
const STOP: &str = "Stop";

/// Hooks can make an agent in Claude Code go on this often in a row. What one says after that is lost.
const MOST_STOPS: u32 = 8;

/// Outside facts that a harness leaves out of its hook JSON.
#[derive(Clone, Copy, Default)]
pub struct EventContext<'a> {
    /// The session id from the hook's environment (`KIRO_SESSION_ID`), when set.
    pub session_id: Option<&'a str>,
    /// The harness home, for session metadata stored beside the event.
    pub home: Option<&'a Path>,
}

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
    /// Where it runs, if the event says so.
    pub directory: Option<PathBuf>,
    /// The session whose agent can be told something now. None when a sub-agent runs the command, and
    /// where nobody would read it before a tool.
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
    /// An explicit title reported by Claude Code at prompt submission.
    pub session_title: Option<String>,
    pub(crate) marked_prompt: Option<String>,
    /// What the agent of the session said last, where the end of a turn tells that.
    pub last_message: Option<String>,
    /// Why its turn failed, where the event tells that.
    pub failure: Option<String>,
    pub directory: PathBuf,
    /// Not every event names it.
    pub model: Option<String>,
    pub effort: Effort,
    /// Where its harness writes down the conversation, if the event says so.
    pub transcript: Option<PathBuf>,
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
        resumed: bool,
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
            Self::Kiro => &[
                PROMPT, BEFORE_TOOL, PERMISSION, AFTER_TOOL, STOP, "SessionEnd",
            ],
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
            Self::Kiro => "execute_bash",
        }
    }

    /// The tool that asks the user something, if no other event says so.
    fn question_tool(self) -> Option<&'static str> {
        match self {
            Self::ClaudeCode | Self::OpenCode | Self::Kiro => None,
            Self::Codex => Some("request_user_input"),
            Self::Antigravity => Some("ask_question"),
        }
    }

    /// Reads one event.
    pub fn event(self, input: impl Read, context: EventContext<'_>) -> serde_json::Result<Event> {
        let event: Value = serde_json::from_reader(input)?;
        let command = self.command(&event, context).map(Event::Command);
        let meaning = command.or_else(|| self.session(&event, context).map(Event::Session));
        Ok(meaning.unwrap_or(Event::Other))
    }

    /// The shell command that is about to run.
    fn command(self, event: &Value, context: EventContext<'_>) -> Option<Command> {
        let (name, command) = match self {
            Self::ClaudeCode | Self::Codex | Self::OpenCode | Self::Kiro => {
                ("/hook_event_name", "/tool_input/command")
            }
            Self::Antigravity => ("/hookEventName", "/toolCall/args/CommandLine"),
        };
        let event_name = text(event, name)?;
        let is_shell = event_name == BEFORE_TOOL && self.tool(event)? == self.shell_tool();
        let line = text(event, command).filter(|_| is_shell)?.to_owned();
        let id = self.session_id(event, context);
        let sub_agent = id.and_then(|id| self.sub_agent(id, event));
        let is_background = self.is_own_background(event, context);
        let reader = match self {
            Self::ClaudeCode | Self::Codex | Self::OpenCode if !is_background => {
                id.filter(|_| sub_agent.is_none())
            }
            _ => None,
        };
        Some(Command {
            line,
            directory: text(event, "/cwd").map(PathBuf::from),
            reader: reader.map(str::to_owned),
            session: self.session_at(event_name, Phase::Step, event, context),
        })
    }

    /// What the event says about its session.
    fn session(self, event: &Value, context: EventContext<'_>) -> Option<SessionEvent> {
        let name = match self {
            Self::ClaudeCode | Self::Codex | Self::OpenCode | Self::Kiro => "/hook_event_name",
            Self::Antigravity => "/hookEventName",
        };
        let event_name = text(event, name)?;
        let phase = self.phase(event_name, event, context)?;
        self.session_at(event_name, phase, event, context)
    }

    fn session_at(
        self,
        event_name: &str,
        phase: Phase,
        event: &Value,
        context: EventContext<'_>,
    ) -> Option<SessionEvent> {
        if self.is_own_background(event, context) {
            return None;
        }
        let id = self.session_id(event, context)?;
        let sub_agent = self.sub_agent(id, event);
        let is_own = sub_agent.is_none();
        let (model, effort) = if is_own {
            self.model_and_effort(event_name, id, event, context)
        } else {
            (None, Effort::Unchanged)
        };
        let from_window = match self {
            Self::OpenCode => text(event, "/side") == Some("window"),
            // Its lease may be gone by the time that it ends.
            Self::Kiro if !matches!(phase, Phase::Ended { .. }) => context
                .home
                .is_some_and(|home| crate::kiro::window(home, id).is_some()),
            _ => true,
        };
        Some(SessionEvent {
            id: id.to_owned(),
            agent: sub_agent.unwrap_or(id).to_owned(),
            agent_kind: self.agent_kind(event).filter(|_| !is_own),
            marked_prompt: match (self, event_name) {
                (Self::Codex | Self::ClaudeCode, PROMPT) if is_own => text(event, "/prompt")
                    .and_then(|s| s.strip_prefix("jev: "))
                    .filter(|s| s.len() <= 1500 && !s.trim().is_empty())
                    .map(str::to_owned),
                _ => None,
            },
            session_title: match (self, event_name) {
                (Self::ClaudeCode, PROMPT) => non_empty(event, "/session_title").map(str::to_owned),
                _ => None,
            },
            last_message: non_empty(event, "/last_assistant_message")
                .filter(|_| is_own && event_name == STOP && self.worker().tells_answers())
                .map(str::to_owned),
            failure: failure(event).filter(|_| is_own && phase == Phase::Failed),
            phase,
            directory: text(event, "/cwd")?.into(),
            model,
            effort,
            transcript: transcript(event).filter(|_| is_own).map(Path::to_path_buf),
            from_window,
            wait_for_window: self == Self::OpenCode
                && event.get("wait_for_window") != Some(&json!(false)),
        })
    }

    /// True for a background run that the harness conducts in its own home rather than a session.
    fn is_own_background(self, event: &Value, context: EventContext<'_>) -> bool {
        self == Self::Codex
            && context
                .home
                .zip(text(event, "/cwd"))
                .is_some_and(|(home, cwd)| Path::new(cwd).starts_with(home.join("memories")))
    }

    fn model_and_effort(
        self,
        event_name: &str,
        id: &str,
        event: &Value,
        context: EventContext<'_>,
    ) -> (Option<String>, Effort) {
        if self == Self::Kiro {
            return context.home.map_or((None, Effort::Unchanged), |home| {
                crate::kiro::session_meta(home, id)
            });
        }
        let field = if self == Self::Antigravity {
            "/modelName"
        } else {
            "/model"
        };
        (
            non_empty(event, field).map(str::to_owned),
            self.effort(event_name, id, event),
        )
    }

    /// The id of the session that the event belongs to.
    fn session_id<'a>(self, event: &'a Value, context: EventContext<'a>) -> Option<&'a str> {
        match self {
            Self::ClaudeCode | Self::Codex | Self::OpenCode => non_empty(event, "/session_id"),
            Self::Antigravity => non_empty(event, "/rootConversationId")
                .or_else(|| non_empty(event, "/conversationId")),
            Self::Kiro => context
                .session_id
                .filter(|id| !id.is_empty())
                .or_else(|| non_empty(event, "/session_id")),
        }
    }

    /// The sub-agent that sends the event, if it is one.
    fn sub_agent<'a>(self, session_id: &str, event: &'a Value) -> Option<&'a str> {
        let agent = match self {
            Self::ClaudeCode | Self::Codex | Self::OpenCode => non_empty(event, "/agent_id"),
            Self::Antigravity => non_empty(event, "/conversationId"),
            Self::Kiro => non_empty(event, "/session_id"),
        };
        agent.filter(|agent| *agent != session_id)
    }

    fn agent_kind(self, event: &Value) -> Option<String> {
        match self {
            Self::ClaudeCode | Self::Codex | Self::OpenCode => {
                non_empty(event, "/agent_type").map(str::to_owned)
            }
            Self::Antigravity | Self::Kiro => None,
        }
    }

    fn effort(self, event_name: &str, id: &str, event: &Value) -> Effort {
        let chosen = || {
            self.chosen_effort(id, transcript(event), None)
                .unwrap_or(Effort::Unchanged)
        };
        match self {
            Self::ClaudeCode => match non_empty(event, "/effort/level") {
                Some(level) => Effort::Named(level.to_owned()),
                None if event_name == PROMPT => chosen(),
                // These name the level of every model that has one.
                None if matches!(event_name, BEFORE_TOOL | AFTER_TOOL | STOP)
                    && non_empty(event, "/model").is_some() =>
                {
                    Effort::Default
                }
                None => Effort::Unchanged,
            },
            Self::OpenCode => {
                match non_empty(event, "/effort/level").or_else(|| non_empty(event, "/effort")) {
                    Some("default") => Effort::Default,
                    Some(level) => Effort::Named(level.to_owned()),
                    None => Effort::Unchanged,
                }
            }
            Self::Codex => chosen(),
            Self::Antigravity | Self::Kiro => Effort::Unchanged,
        }
    }

    /// The tool that is called.
    fn tool(self, event: &Value) -> Option<&str> {
        text(
            event,
            match self {
                Self::ClaudeCode | Self::Codex | Self::OpenCode | Self::Kiro => "/tool_name",
                Self::Antigravity => "/toolCall/name",
            },
        )
    }

    fn phase(self, name: &str, event: &Value, context: EventContext<'_>) -> Option<Phase> {
        let is_clear = |field| text(event, field) == Some("clear");
        match (self, name) {
            // Claude Code, Codex and OpenCode send this when they have compacted the conversation.
            (Self::ClaudeCode | Self::Codex | Self::OpenCode, START)
                if text(event, "/source") == Some("compact") =>
            {
                Some(Phase::Compacted)
            }
            (Self::ClaudeCode | Self::Codex | Self::OpenCode, START) => Some(Phase::Opened {
                is_clear: is_clear("/source"),
                resumed: text(event, "/source") == Some("resume"),
            }),
            (Self::ClaudeCode | Self::Codex | Self::OpenCode | Self::Kiro, PROMPT)
            | (Self::Antigravity, "PreInvocation") => Some(Phase::Prompt),
            (Self::ClaudeCode | Self::Codex | Self::OpenCode | Self::Kiro, PERMISSION) => {
                Some(Phase::Question)
            }
            (_, BEFORE_TOOL) => {
                if self
                    .question_tool()
                    .is_some_and(|question| self.tool(event) == Some(question))
                {
                    return Some(Phase::Question);
                }
                let id = self.session_id(event, context)?;
                self.sub_agent(id, event).map(|_| Phase::Step)
            }
            (Self::ClaudeCode | Self::Codex | Self::OpenCode | Self::Kiro, AFTER_TOOL)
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
            (Self::Codex | Self::Kiro, STOP) => Some(Phase::Stop { sub_agents: None }),
            (Self::ClaudeCode | Self::OpenCode, "StopFailure") => Some(Phase::Failed),
            (Self::ClaudeCode | Self::Codex | Self::OpenCode, "Interrupt") => {
                Some(Phase::Interrupted)
            }
            (Self::ClaudeCode | Self::OpenCode, "SessionEnd") => Some(Phase::Ended {
                is_clear: is_clear("/reason"),
            }),
            (Self::Kiro, "SessionEnd") => Some(Phase::Ended {
                is_clear: text(event, "/reason") == Some("other"),
            }),
            (Self::Codex, "SessionEnd") => Some(Phase::Ended { is_clear: false }),
            _ => None,
        }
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

/// Claude Code repeats what its user sees as the last message, and names the kind of error besides.
fn failure(event: &Value) -> Option<String> {
    let mut places = [
        "/last_assistant_message", "/error_details", "/error", "/terminationReason",
    ]
    .into_iter();
    places.find_map(|place| non_empty(event, place).map(str::to_owned))
}

fn transcript(event: &Value) -> Option<&Path> {
    non_empty(event, "/transcript_path").map(Path::new)
}

fn text<'a>(event: &'a Value, pointer: &str) -> Option<&'a str> {
    event.pointer(pointer)?.as_str()
}

fn non_empty<'a>(event: &'a Value, pointer: &str) -> Option<&'a str> {
    text(event, pointer).filter(|value| !value.is_empty())
}

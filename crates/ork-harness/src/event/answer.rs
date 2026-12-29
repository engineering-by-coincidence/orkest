//! How a hook formats its answer for each harness.

use serde_json::{Value, json};

use super::{AFTER_TOOL, BEFORE_TOOL, MOST_STOPS, PROMPT, START, STOP};
use crate::Harness;

/// How a hook writes its answer to standard output.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Answer {
    Text(String),
    Json(Value),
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
    /// Right after a tool finishes.
    AfterTool,
    /// When it has nothing more to say. This makes it go on.
    Stop,
}

impl Harness {
    /// The answer that keeps the command from running and tells the agent why.
    pub fn refusal(self, reason: &str) -> Value {
        match self {
            Self::ClaudeCode | Self::Codex | Self::OpenCode | Self::Kiro => json!({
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
        match self {
            Self::Kiro => false,
            Self::ClaudeCode => stops <= MOST_STOPS,
            Self::Codex | Self::Antigravity | Self::OpenCode => true,
        }
    }

    /// The answer that tells the agent something, or sets the title of its session.
    pub fn answer(self, moment: Moment, text: Option<&str>, title: Option<&str>) -> Option<Answer> {
        let title = title.filter(|_| (self, moment) == (Self::ClaudeCode, Moment::Prompt));
        if text.is_none() && title.is_none() {
            return None;
        }
        let event = match moment {
            Moment::Start => START,
            Moment::Prompt => PROMPT,
            Moment::Command => BEFORE_TOOL,
            Moment::AfterTool => AFTER_TOOL,
            Moment::Stop => STOP,
        };
        let value = match (self, moment, text) {
            (Self::Kiro, Moment::Prompt, Some(text)) => return Some(Answer::Text(text.to_owned())),
            (Self::Codex, Moment::Stop, Some(text)) => {
                json!({ "decision": "block", "reason": text })
            }
            (Self::Antigravity, Moment::Stop, Some(text)) => {
                json!({ "decision": "continue", "reason": text })
            }
            (Self::Antigravity, _, Some(text)) => json!({
                "injectSteps": [{ "systemMessage": { "systemMessage": text } }],
            }),
            (Self::ClaudeCode | Self::Codex | Self::OpenCode, _, _)
            | (Self::Kiro, Moment::AfterTool, Some(_)) => {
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
            (Self::Kiro, _, _) | (Self::Antigravity, _, None) => return None,
        };
        Some(Answer::Json(value))
    }
}

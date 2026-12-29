//! The tools: what a client is told about them, and what it sends for them.

use ork_harness::Harness;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// The most seconds that a call may wait for mail. Codex gives up on a call after 60.
pub(crate) const LONGEST_WAIT: u64 = 50;

/// A call, as a client sends it.
#[derive(Deserialize)]
pub(crate) struct Call {
    name: String,
    #[serde(default)]
    arguments: Map<String, Value>,
    /// What the harness has added to it.
    #[serde(default, rename = "_meta")]
    pub(crate) added: Value,
}

#[derive(Deserialize)]
#[serde(tag = "name", content = "arguments", rename_all = "snake_case")]
pub(crate) enum Tool {
    Status {},
    Focus {
        text: String,
    },
    MailSend {
        to: String,
        text: String,
        #[serde(default)]
        quiet: bool,
    },
    MailRead {
        #[serde(default)]
        wait: u64,
    },
    MailAck {
        ids: Vec<String>,
    },
}

impl Call {
    /// The tool that it names, with its arguments.
    pub(crate) fn tool(&self) -> Result<Tool, serde_json::Error> {
        serde_json::from_value(json!({ "name": self.name, "arguments": self.arguments }))
    }
}

/// What an agent of this harness can call.
pub(crate) fn list(harness: Harness) -> Vec<Value> {
    let mut tools = vec![
        tool(
            "status",
            "Lists the agent sessions that are open on this machine: name, state, harness, model, \
             directory, and what each one does. Shows which commands are running or queued in the gate.",
            true,
            &json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "focus",
            "Says what this session does, for the other agents.",
            false,
            &json!({
                "type": "object",
                "properties": {
                    "text": {
                        "type": "string",
                        "description": "A short task title without secrets or agent names. Empty text clears it.",
                    },
                },
                "required": ["text"],
            }),
        ),
        tool(
            "mail_send",
            "Sends a message to another agent session, whatever program it runs in. An idle one wakes \
             up for it.",
            false,
            &json!({
                "type": "object",
                "properties": {
                    "to": {
                        "type": "string",
                        "description": "The name or id of a session as `status` shows it, or \"project\" \
                            for every other one in this project.",
                    },
                    "text": { "type": "string" },
                    "quiet": {
                        "type": "boolean",
                        "description": "Only for news that can wait: an idle agent does not wake up for \
                            it. Never for an answer.",
                    },
                },
                "required": ["to", "text"],
            }),
        ),
        tool(
            "mail_read",
            "Shows the messages that this session has not read.",
            true,
            &json!({
                "type": "object",
                "properties": {
                    "wait": {
                        "type": "integer",
                        "minimum": 0,
                        "maximum": LONGEST_WAIT,
                        "description": "Wait this many seconds for a message if there is none.",
                    },
                },
            }),
        ),
    ];
    // In Antigravity a message counts as read once its agent has seen it.
    if harness != Harness::Antigravity {
        tools.push(mail_ack());
    }
    tools
}

fn mail_ack() -> Value {
    tool(
        "mail_ack",
        "Marks messages as read, so that no hook shows them again.",
        false,
        &json!({
            "type": "object",
            "properties": {
                "ids": {
                    "type": "array",
                    "items": { "type": "string" },
                    "minItems": 1,
                    "description": "The ids that the messages came with.",
                },
            },
            "required": ["ids"],
        }),
    )
}

fn tool(name: &str, description: &str, only_reads: bool, schema: &Value) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": schema,
        // Harnesses ask their user before they call a tool that may destroy something, or reach further
        // than this machine.
        "annotations": {
            "readOnlyHint": only_reads,
            "destructiveHint": false,
            "openWorldHint": false,
        },
        // Without this, an agent in Claude Code has to search for a tool first, and forgets what for.
        "_meta": { "anthropic/alwaysLoad": true },
    })
}

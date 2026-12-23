//! The MCP server of ork among those of a harness.
//!
//! Claude Code and Antigravity keep them in a JSON file: its text goes in here, and new text comes out.
//! Codex keeps them in a TOML file, which its own program edits.

use std::path::Path;
use std::process::Command;

use serde_json::{Result, Value, json};

use crate::app_server::AppServer;
use crate::json::{Layout, Members};
use crate::process::CallError;
use crate::{Harness, Obstacle, Outcome, State, Task};

/// The name of the server. An agent sees it in front of the names of its tools.
const NAME: &str = "ork";

/// The server that this one replaces. Two mailboxes split the mail, so it goes when this one comes in.
const PREVIOUS: &str = "peer-mailbox";

/// The member of a JSON file that holds the servers.
const SERVERS: &str = "mcpServers";

/// Puts the server in and takes the previous one out. What a user has added to its entry stays.
pub(crate) fn install(harness: Harness, text: &str, ork: &Path) -> Result<String> {
    let layout = Layout::of(text);
    let mut root = Members::of(text)?;
    let mut servers = Members::of(root.get(SERVERS).unwrap_or("{}"))?;
    let mut own = Members::of(servers.get(NAME).unwrap_or("{}"))?;
    own.set("command", layout.value(3, &ork)?);
    own.set("args", layout.value(3, &arguments(harness))?);
    servers.set(NAME, layout.object(2, &own)?);
    servers.retain(|name, _| name != PREVIOUS);
    root.set(SERVERS, layout.object(1, &servers)?);
    layout.object(0, &root)
}

/// Takes the server out and leaves everything else as it was.
pub(crate) fn remove(text: &str) -> Result<String> {
    let layout = Layout::of(text);
    let mut root = Members::of(text)?;
    let mut servers = Members::of(root.get(SERVERS).unwrap_or("{}"))?;
    if servers.get(NAME).is_none() {
        return Ok(text.to_owned());
    }
    servers.retain(|name, _| name != NAME);
    root.set(SERVERS, layout.object(1, &servers)?);
    root.retain(|name, _| name != SERVERS || !servers.is_empty());
    layout.object(0, &root)
}

/// True when the user has switched the server off, which only Antigravity notes there.
pub(crate) fn is_off(text: &str) -> bool {
    let is_off = || {
        let root = Members::of(text).ok()?;
        let servers = Members::of(root.get(SERVERS)?).ok()?;
        let own = Members::of(servers.get(NAME)?).ok()?;
        Some(own.get("disabled")? == "true")
    };
    is_off().unwrap_or_default()
}

/// What ork is told when a harness starts it as a server.
fn arguments(harness: Harness) -> [&'static str; 2] {
    ["mcp", harness.name()]
}

/// Puts the server in, looks for it, or takes it out, in a home of Codex. Codex edits its file itself, in
/// one step, and keeps what the user has set for the server.
pub(crate) fn in_codex(
    codex: &Path,
    home: &Path,
    task: Task,
    ork: &Path,
    variables: &[&str],
) -> std::result::Result<Outcome, CallError> {
    let mut codex = AppServer::start(Command::new(codex).env("CODEX_HOME", home))?;
    let settings = codex.ask("config/read", &json!({}))?;
    let server = |name: &str| settings.pointer(&format!("/config/mcp_servers/{name}"));
    let own = server(NAME);
    let (command, arguments) = (ork.to_string_lossy(), json!(arguments(Harness::Codex)));
    let variables = passed_on(own, variables);
    let is_right = own.is_some_and(|own| {
        own["command"] == *command && own["args"] == arguments && own["env_vars"] == variables
    });
    let is_current = is_right && server(PREVIOUS).is_none();
    let (state, edits) = match task {
        Task::Install if !is_current => {
            let edits = vec![
                edit(PREVIOUS, &Value::Null),
                edit(&format!("{NAME}.command"), &json!(command)),
                edit(&format!("{NAME}.args"), &arguments),
                edit(&format!("{NAME}.env_vars"), &variables),
            ];
            (State::Installed, edits)
        }
        Task::Install => (State::Installed, vec![]),
        Task::Remove if own.is_some() => (State::Missing, vec![edit(NAME, &Value::Null)]),
        Task::Check if is_current => (State::Installed, vec![]),
        Task::Check if own.is_some() => (State::Outdated, vec![]),
        Task::Check | Task::Remove => (State::Missing, vec![]),
    };
    let has_changed = !edits.is_empty();
    if has_changed {
        codex.ask("config/batchWrite", &json!({ "edits": edits }))?;
    }
    let is_off = state == State::Installed && own.is_some_and(|own| own["enabled"] == false);
    Ok(Outcome {
        state,
        has_changed,
        obstacle: is_off.then_some(Obstacle::Off),
    })
}

/// The names of the variables that Codex is to pass on: those that the user has listed, and these.
fn passed_on(own: Option<&Value>, variables: &[&str]) -> Value {
    let listed = own.and_then(|own| own["env_vars"].as_array());
    let mut names = listed.cloned().unwrap_or_default();
    for name in variables.iter().map(|name| json!(name)) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    Value::Array(names)
}

/// A change to the settings of a server, for Codex. Without a value it takes them out.
fn edit(path: &str, value: &Value) -> Value {
    let path = format!("mcp_servers.{path}");
    json!({ "keyPath": path, "mergeStrategy": "replace", "value": value })
}

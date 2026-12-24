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

/// Puts the server in and takes the previous one out, leaving unrelated servers with the same names
/// untouched. What a user has added to an existing ork entry stays.
pub(crate) fn install(harness: Harness, text: &str, ork: &Path) -> Result<String> {
    edit_servers(text, |layout, servers| {
        let can_write = parsed(servers, NAME)?.as_ref().is_none_or(is_own_server);
        let drop_prev = parsed(servers, PREVIOUS)?
            .as_ref()
            .is_some_and(is_previous_server);
        if can_write {
            let mut own = Members::of(servers.get(NAME).unwrap_or("{}"))?;
            own.set("command", layout.value(3, &ork)?);
            own.set("args", layout.value(3, &arguments(harness))?);
            servers.set(NAME, layout.object(2, &own)?);
        }
        if drop_prev {
            servers.retain(|name, _| name != PREVIOUS);
        }
        Ok(can_write || drop_prev)
    })
}

/// Takes the server out if it is ork's own, and leaves everything else as it was.
pub(crate) fn remove(text: &str) -> Result<String> {
    edit_servers(text, |_, servers| {
        let drop_own = parsed(servers, NAME)?.as_ref().is_some_and(is_own_server);
        if drop_own {
            servers.retain(|name, _| name != NAME);
        }
        Ok(drop_own)
    })
}

fn parsed(servers: &Members, name: &str) -> Result<Option<Value>> {
    servers.get(name).map(serde_json::from_str).transpose()
}

fn edit_servers(
    text: &str,
    change: impl FnOnce(&Layout<'_>, &mut Members) -> Result<bool>,
) -> Result<String> {
    let layout = Layout::of(text);
    let mut root = Members::of(text)?;
    let mut servers = Members::of(root.get(SERVERS).unwrap_or("{}"))?;
    if !change(&layout, &mut servers)? {
        return Ok(text.to_owned());
    }
    root.set(SERVERS, layout.object(1, &servers)?);
    root.retain(|name, _| name != SERVERS || !servers.is_empty());
    layout.object(0, &root)
}

/// Reports any unrelated `ork` or `peer-mailbox` entry in a JSON server configuration.
pub(crate) fn foreign_obstacle(task: Task, text: &str) -> Option<Obstacle> {
    if task == Task::Remove {
        return None;
    }
    let servers = Members::of(Members::of(text).ok()?.get(SERVERS)?).ok()?;
    let foreign_ork = parsed(&servers, NAME)
        .ok()?
        .is_some_and(|v| !is_own_server(&v));
    let foreign_prev = parsed(&servers, PREVIOUS)
        .ok()?
        .is_some_and(|v| !is_previous_server(&v));
    conflict(foreign_ork, foreign_prev)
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

/// True when an `ork` entry starts `ork` or `ork2` with `mcp` as its subcommand.
fn is_own_server(entry: &Value) -> bool {
    let cmd = entry
        .get("command")
        .and_then(Value::as_str)
        .and_then(|c| Path::new(c).file_name());
    let is_ork = cmd
        .and_then(|n| n.to_str())
        .is_some_and(|n| matches!(n, "ork" | "ork2"));
    let first = entry
        .get("args")
        .and_then(Value::as_array)
        .and_then(|a| a.first());
    is_ork && first.and_then(Value::as_str) == Some("mcp")
}

/// True when a `peer-mailbox` entry has one of the exact forms written by the previous tool.
fn is_previous_server(entry: &Value) -> bool {
    let is_url = ["url", "serverUrl", "httpUrl"]
        .into_iter()
        .filter_map(|key| entry.get(key).and_then(Value::as_str))
        .any(is_previous_url);
    let is_script = entry
        .get("args")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|arg| Path::new(arg).file_name().and_then(|n| n.to_str()) == Some("mailbox_mcp.py"));
    is_url || is_script
}

fn is_previous_url(url: &str) -> bool {
    url.strip_prefix("http://127.0.0.1:")
        .and_then(|rest| rest.strip_suffix("/mcp"))
        .is_some_and(|port| {
            !port.is_empty()
                && port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|n| n > 0)
        })
}

fn conflict(foreign_ork: bool, foreign_previous: bool) -> Option<Obstacle> {
    match (foreign_ork, foreign_previous) {
        (true, true) => Some(Obstacle::ForeignBoth),
        (true, false) => Some(Obstacle::ForeignServer),
        (false, true) => Some(Obstacle::ForeignPrevious),
        (false, false) => None,
    }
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
    let (own, previous) = (server(NAME), server(PREVIOUS));
    let (own_ok, drop_prev) = (
        own.is_none_or(is_own_server),
        previous.is_some_and(is_previous_server),
    );
    let foreign_prev = task != Task::Remove && previous.is_some() && !drop_prev;
    let (command, args) = (ork.to_string_lossy(), json!(arguments(Harness::Codex)));
    let vars = passed_on(own.filter(|_| own_ok), variables);
    let is_right = own_ok
        && own.is_some_and(|o| {
            o["command"] == *command && o["args"] == args && o["env_vars"] == vars
        });
    let installed = if own_ok {
        State::Installed
    } else {
        State::Missing
    };
    let mut edits = Vec::new();
    let state = match task {
        Task::Install => {
            if drop_prev {
                edits.push(edit(PREVIOUS, &Value::Null));
            }
            if own_ok && !is_right {
                for (k, v) in [
                    ("command", json!(command)),
                    ("args", args),
                    ("env_vars", vars),
                ] {
                    edits.push(edit(&format!("{NAME}.{k}"), &v));
                }
            }
            installed
        }
        Task::Remove => {
            if own_ok && own.is_some() {
                edits.push(edit(NAME, &Value::Null));
            }
            State::Missing
        }
        Task::Check if is_right && !drop_prev => State::Installed,
        Task::Check if own_ok && own.is_some() => State::Outdated,
        Task::Check => State::Missing,
    };
    let has_changed = !edits.is_empty();
    if has_changed {
        codex.ask("config/batchWrite", &json!({ "edits": edits }))?;
    }
    let is_off = state == State::Installed && own.is_some_and(|own| own["enabled"] == false);
    let obstacle = (task != Task::Remove)
        .then(|| conflict(!own_ok, foreign_prev).or_else(|| is_off.then_some(Obstacle::Off)))
        .flatten();
    Ok(Outcome {
        state,
        has_changed,
        obstacle,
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

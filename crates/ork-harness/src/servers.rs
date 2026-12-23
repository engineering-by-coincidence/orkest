//! The MCP server of ork among those of a harness.
//!
//! Claude Code and Antigravity keep them in a JSON file: its text goes in here, and new text comes out.
//! Codex keeps them in a TOML file, which its own program edits.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use serde_json::Result;

use crate::json::{Layout, Members};
use crate::process::{self, CallError};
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

/// The program of Codex, for one of its homes.
pub(crate) struct Codex<'a> {
    program: &'a Path,
    home: &'a Path,
}

/// What Codex says about a server.
#[derive(Deserialize)]
struct Server {
    enabled: bool,
    transport: Transport,
}

/// How it reaches the server. One that it does not start has no command.
#[derive(Deserialize)]
struct Transport {
    command: Option<PathBuf>,
    #[serde(default)]
    args: Vec<String>,
}

impl<'a> Codex<'a> {
    pub(crate) fn new(program: &'a Path, home: &'a Path) -> Self {
        Self { program, home }
    }

    pub(crate) fn handle(&self, task: Task, ork: &Path) -> std::result::Result<Outcome, CallError> {
        let arguments = arguments(Harness::Codex);
        let (own, previous) = (self.server(NAME)?, self.server(PREVIOUS)?);
        let is_right = own.as_ref().is_some_and(|own| {
            own.transport.command.as_deref() == Some(ork) && own.transport.args == arguments
        });
        let is_current = is_right && previous.is_none();
        let (state, has_changed) = match task {
            Task::Install => {
                if previous.is_some() {
                    self.call(&["remove", PREVIOUS])?;
                }
                if !is_right {
                    let ork = ork.to_string_lossy();
                    self.call(&[&["add", NAME, "--", &ork], &arguments[..]].concat())?;
                }
                (State::Installed, !is_current)
            }
            Task::Remove => {
                if own.is_some() {
                    self.call(&["remove", NAME])?;
                }
                (State::Missing, own.is_some())
            }
            Task::Check if is_current => (State::Installed, false),
            Task::Check if own.is_some() => (State::Outdated, false),
            Task::Check => (State::Missing, false),
        };
        let is_off = is_right && own.is_some_and(|own| !own.enabled);
        Ok(Outcome {
            state,
            has_changed,
            obstacle: (is_off && state == State::Installed).then_some(Obstacle::Off),
        })
    }

    /// Asks for a server. Codex refuses when it has none with that name.
    fn server(&self, name: &str) -> std::result::Result<Option<Server>, CallError> {
        match self.call(&["get", name, "--json"]) {
            Err(CallError::Refused(_)) => Ok(None),
            answer => Ok(serde_json::from_slice(&answer?).ok()),
        }
    }

    fn call(&self, arguments: &[&str]) -> std::result::Result<Vec<u8>, CallError> {
        let mut codex = Command::new(self.program);
        codex.arg("mcp").args(arguments);
        process::run(codex.env("CODEX_HOME", self.home))
    }
}

//! What each harness sends and understands, where it keeps its hooks and its MCP servers, and how it
//! works for ork without a person.
//!
//! The facts behind this crate come from tests against the real programs. They are in
//! docs/harnesses.

mod app_server;
mod event;
mod file;
mod hooks;
mod installation;
mod jev;
mod json;
mod kiro;
mod models;
mod open;
mod opencode;
mod process;
mod servers;
mod stream;
mod transcript;
mod trust;
mod turn;
pub mod usage;
mod wake;
mod worker;

use std::path::{Path, PathBuf};

use serde_json::Value;

pub use crate::event::{Answer, Command, Effort, Event, EventContext, Moment, Phase, SessionEvent};
pub use crate::file::FileError;
pub use crate::installation::{
    Installation, Obstacle, Outcome, Part, Places, Programs, SetupError, State, Task,
};
pub use crate::models::Model;
pub use crate::open::{Opened, Opening};
pub use crate::process::CallError;
pub use crate::stream::{News, Stream};
pub use crate::turn::Turn;
pub use crate::wake::{Notice, Route, WakeError};
pub use crate::worker::{Launcher, Worker, is_of_a_session};

/// An agent's program that calls ork.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Harness {
    ClaudeCode,
    Codex,
    Antigravity,
    OpenCode,
    Kiro,
}

impl Harness {
    pub const ALL: [Self; 5] = [
        Self::ClaudeCode,
        Self::Codex,
        Self::Antigravity,
        Self::OpenCode,
        Self::Kiro,
    ];

    /// Its worker counterpart.
    pub const fn worker(self) -> Worker {
        match self {
            Self::ClaudeCode => Worker::ClaudeCode,
            Self::Codex => Worker::Codex,
            Self::Antigravity => Worker::Antigravity,
            Self::OpenCode => Worker::OpenCode,
            Self::Kiro => Worker::Kiro,
        }
    }

    /// Its name on the command line and in reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::OpenCode => "opencode",
            Self::Kiro => "kiro",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|harness| harness.name() == name)
    }

    /// What ork installs into a home of this harness.
    pub fn parts(self) -> &'static [Part] {
        match self {
            Self::OpenCode | Self::Kiro => &[Part::Hooks],
            Self::ClaudeCode | Self::Codex | Self::Antigravity => &Part::ALL,
        }
    }

    /// The variable that holds the id of a session, for the shell commands of its agent. A sub-agent
    /// has the same one there, although it may have an id of its own in another.
    pub fn session_variable(self) -> &'static str {
        match self {
            Self::ClaudeCode => "CLAUDE_CODE_SESSION_ID",
            Self::Codex => "CODEX_SESSION_ID",
            Self::Antigravity => "ANTIGRAVITY_ROOT_CONVERSATION_ID",
            Self::OpenCode => "OPENCODE_SESSION_ID",
            Self::Kiro => "KIRO_SESSION_ID",
        }
    }

    /// The session that calls a tool of an MCP server, in what its harness adds to the call. A sub-agent
    /// calls for its session here, too. Claude Code says nothing about it, but it starts a server for
    /// each of its processes.
    pub fn caller(self, added: &Value) -> Option<&str> {
        let id = match self {
            Self::ClaudeCode | Self::OpenCode | Self::Kiro => return None,
            Self::Codex => "sessionId",
            Self::Antigravity => "antigravity.google/root_conversation_id",
        };
        added.get(id)?.as_str()
    }

    /// The file that it keeps locked while a session is open. Only Antigravity has one.
    pub fn lock(self, user_home: &Path, session: &str) -> Option<PathBuf> {
        let locks = user_home.join(".gemini/antigravity-cli/presence");
        (self == Self::Antigravity).then(|| locks.join(format!("{session}.lock")))
    }

    /// The process that a marker of a running turn is named after. Only Kiro has such markers.
    pub fn turn_process(self, harness_home: &Path, session: &str) -> Option<u32> {
        (self == Self::Kiro)
            .then(|| kiro::window(harness_home, session))
            .flatten()
    }
}

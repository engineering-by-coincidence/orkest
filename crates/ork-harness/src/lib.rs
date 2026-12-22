//! What each harness sends and understands, and where it keeps its hooks.
//!
//! The facts behind this crate come from tests against the real programs. They are in
//! docs/harnesses.

mod event;
mod file;
mod hooks;
mod installation;
mod json;
mod trust;

pub use crate::file::FileError;
pub use crate::installation::{Installation, Obstacle, Places, State};

/// An agent's program that calls ork before it runs a shell command.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Harness {
    ClaudeCode,
    Codex,
    Antigravity,
}

impl Harness {
    pub const ALL: [Self; 3] = [Self::ClaudeCode, Self::Codex, Self::Antigravity];

    /// Its name on the command line and in reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
        }
    }
}

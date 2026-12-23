//! The CLIs that work for ork without a person.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;

/// What starts the variables that a harness sets for the processes of one session.
const OF_A_SESSION: [&str; 5] = [
    "CLAUDECODE", "CLAUDE_CODE_", "CLAUDE_PID", "CODEX_", "ANTIGRAVITY_",
];

/// The ones among them that say whose account it is.
const OF_AN_ACCOUNT: [&str; 5] = [
    "CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX",
    "CODEX_API_KEY", "CODEX_HOME",
];

/// A CLI that takes a task or a question.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Worker {
    ClaudeCode,
    Codex,
    Antigravity,
    OpenCode,
    Kiro,
}

impl Worker {
    pub const ALL: [Self; 5] = [
        Self::ClaudeCode,
        Self::Codex,
        Self::Antigravity,
        Self::OpenCode,
        Self::Kiro,
    ];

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
        Self::ALL.into_iter().find(|worker| worker.name() == name)
    }

    /// What it is called in a shell.
    pub fn program(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "agy",
            Self::OpenCode => "opencode",
            Self::Kiro => "kiro-cli",
        }
    }
}

/// Whether a harness sets this variable for the processes of a session. A worker that is started from
/// there must not have it, or it takes that session for its own.
pub fn is_of_a_session(variable: &str) -> bool {
    OF_A_SESSION.iter().any(|start| variable.starts_with(start))
        && !OF_AN_ACCOUNT.contains(&variable)
}

/// What it takes to start a worker.
pub struct Launcher {
    pub program: PathBuf,
    /// The variables that it must not have.
    pub without: Vec<OsString>,
}

impl Launcher {
    pub(crate) fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        for variable in &self.without {
            command.env_remove(variable);
        }
        command
    }
}

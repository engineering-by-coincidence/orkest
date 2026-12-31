//! The CLIs that work for ork without a person.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What starts the variables that a harness sets for the processes of one session.
const OF_A_SESSION: [&str; 9] = [
    "CLAUDECODE", "CLAUDE_CODE_", "CLAUDE_PID", "CODEX_", "ANTIGRAVITY_", "OPENCODE_SESSION_",
    "OPENCODE_TERMINAL", "ORK_OPENCODE_", "KIRO_SESSION_ID",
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

    /// Whether the end of a turn tells ork what the agent said last. The agents of the others have to
    /// pass that on themselves.
    pub fn tells_answers(self) -> bool {
        matches!(self, Self::ClaudeCode | Self::Codex)
    }

    /// The home that holds its login, inside that of the user. Kiro has only one login, elsewhere, so there
    /// this stands for it.
    pub fn usual_home(self) -> &'static str {
        match self {
            Self::ClaudeCode => ".claude",
            Self::Codex => ".codex",
            Self::Antigravity => ".gemini",
            Self::OpenCode => ".local/share/opencode",
            Self::Kiro => ".kiro",
        }
    }

    /// The variable that names another one.
    pub fn home_variable(self) -> Option<&'static str> {
        match self {
            Self::ClaudeCode => Some("CLAUDE_CONFIG_DIR"),
            Self::Codex => Some("CODEX_HOME"),
            Self::Antigravity | Self::OpenCode | Self::Kiro => None,
        }
    }

    /// The variables that it prefers to that login. The first one that is set wins.
    pub fn account_variables(self) -> &'static [&'static str] {
        match self {
            Self::ClaudeCode => &[
                "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY",
                "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN",
            ],
            Self::Codex => &["CODEX_API_KEY"],
            Self::Antigravity | Self::OpenCode | Self::Kiro => &[],
        }
    }

    /// The variables that have it use another login than the one in its home. One of `opencode` counts
    /// for a single provider, so its account keeps the name of its home.
    pub fn key_variables(self) -> &'static [&'static str] {
        match self {
            Self::OpenCode => &["OPENROUTER_API_KEY"],
            _ => self.account_variables(),
        }
    }
}

/// Whether a harness sets this variable for the processes of a session. A worker that is started from
/// there must not have it, or it takes that session for its own.
pub fn is_of_a_session(variable: &str) -> bool {
    let is_of_an_account = |worker: Worker| {
        worker.home_variable() == Some(variable) || worker.account_variables().contains(&variable)
    };
    (variable == "OPENCODE" || OF_A_SESSION.iter().any(|start| variable.starts_with(start)))
        && !Worker::ALL.into_iter().any(is_of_an_account)
}

/// What it takes to start a worker.
#[derive(Debug)]
pub struct Launcher {
    pub worker: Worker,
    pub program: PathBuf,
    /// The variables that it must not have.
    pub without: Vec<OsString>,
    /// The home that its variable names. Without one it uses the usual home.
    pub home: Option<PathBuf>,
}

impl Launcher {
    pub(crate) fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        for variable in &self.without {
            command.env_remove(variable);
        }
        if let Some(variable) = self.worker.home_variable() {
            match &self.home {
                Some(home) => command.env(variable, home),
                None => command.env_remove(variable),
            };
        } else if self.worker == Worker::OpenCode {
            match self.home.as_deref().and_then(Path::parent) {
                Some(data) => command.env("XDG_DATA_HOME", data),
                None => command.env_remove("XDG_DATA_HOME"),
            };
        }
        command
    }
}

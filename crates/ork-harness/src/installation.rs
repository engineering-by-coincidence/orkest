//! The places on a machine where a harness keeps its hooks and its MCP servers.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::{error, fmt, fs};

use serde::Serialize;

use crate::file::{self, FileError};
use crate::process::CallError;
use crate::{Harness, hooks, servers, trust};

/// What decides where to look for a harness.
pub struct Places<'a> {
    pub user_home: Option<&'a Path>,
    /// The home that `CLAUDE_CONFIG_DIR` names, which is that of one account.
    pub claude_home: Option<&'a Path>,
    /// The home that `CODEX_HOME` names.
    pub codex_home: Option<&'a Path>,
    /// The directory that `XDG_CONFIG_HOME` names.
    pub xdg_config: Option<&'a Path>,
    /// The directory that `OPENCODE_CONFIG_DIR` names.
    pub opencode_config: Option<&'a Path>,
    /// The home that `KIRO_HOME` names.
    pub kiro_home: Option<&'a Path>,
}

impl<'a> Places<'a> {
    /// The primary home directory for `harness`.
    pub fn home(&self, harness: Harness) -> Option<PathBuf> {
        if harness == Harness::OpenCode {
            return self
                .opencode_config
                .map(Path::to_path_buf)
                .or_else(|| self.xdg_config.map(|dir| dir.join("opencode")))
                .or_else(|| self.user_home.map(|home| home.join(".config/opencode")));
        }
        if harness == Harness::Kiro {
            return self
                .kiro_home
                .map(Path::to_path_buf)
                .or_else(|| self.user_home.map(|home| home.join(".kiro")));
        }
        let name = match harness {
            Harness::ClaudeCode => ".claude",
            Harness::Codex => ".codex",
            Harness::Antigravity => ".gemini/config",
            Harness::OpenCode | Harness::Kiro => return None,
        };
        self.user_home.map(|home| home.join(name))
    }

    /// The home that a variable names, if it is not the usual one.
    pub fn other(&self, harness: Harness) -> Option<&'a Path> {
        let named = match harness {
            Harness::ClaudeCode => self.claude_home,
            Harness::Codex => self.codex_home,
            Harness::Antigravity | Harness::OpenCode | Harness::Kiro => None,
        };
        named.filter(|home| self.home(harness).as_deref() != Some(home))
    }

    fn servers(&self, harness: Harness, home: &Path) -> PathBuf {
        // Claude Code has the file beside its usual home, but inside any other. It is inside that one too
        // when the variable names it.
        let is_beside =
            self.home(harness).as_deref() == Some(home) && self.claude_home != Some(home);
        match (harness, self.user_home) {
            (Harness::ClaudeCode, Some(user_home)) if is_beside => user_home.join(".claude.json"),
            (Harness::ClaudeCode, _) => home.join(".claude.json"),
            (Harness::Codex, _) => home.join("config.toml"),
            (Harness::Antigravity | Harness::OpenCode | Harness::Kiro, _) => {
                home.join("mcp_config.json")
            }
        }
    }
}

/// One home of a harness. Someone with two accounts can have two of them.
#[derive(Debug)]
pub struct Installation {
    pub harness: Harness,
    pub home: PathBuf,
    /// The file that holds its MCP servers.
    servers: PathBuf,
    explicit_codex_home: bool,
}

/// What a harness gets from ork.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Part {
    /// The commands that it runs when something happens in a session.
    Hooks,
    /// The MCP server whose tools its agents call.
    Server,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Task {
    Install,
    Check,
    Remove,
}

/// The programs that this takes.
#[derive(Clone, Copy)]
pub struct Programs<'a> {
    /// The one that a harness is to call.
    pub ork: &'a Path,
    /// The variables that ork reads as a server. Codex has to be told to pass them on.
    pub variables: &'a [&'a str],
    /// Codex answers for its hooks and edits its servers itself.
    pub codex: Option<&'a Path>,
    /// Leave the `OpenCode` plugin alone unless explicitly removing it.
    pub opencode_disabled: bool,
}

/// How a part is after a task.
#[derive(Debug)]
pub struct Outcome {
    pub state: State,
    pub has_changed: bool,
    pub obstacle: Option<Obstacle>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Installed,
    /// Setup skipped this harness by request.
    Disabled,
    /// Something is there, but not all that setup would write.
    Outdated,
    Missing,
}

/// What keeps a harness from using a part, or another entry that setup left alone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Obstacle {
    /// The user has not told Codex yet that they trust a hook, or it has changed since.
    Untrusted,
    /// It is switched off, by itself or with every other one.
    Off,
    /// Codex did not say.
    Unknown,
    /// Another server already uses the name `ork`.
    ForeignServer,
    /// Another plugin already uses the folder `ork`.
    ForeignPlugin,
    /// Another hook file already uses `hooks/ork.json`.
    ForeignHooks,
}

/// Why a part could not be handled. It is as it was.
#[derive(Debug)]
pub enum SetupError {
    File(FileError),
    Codex(CallError),
    NoCodex,
}

impl Installation {
    /// Every home on the machine.
    pub fn all(places: &Places<'_>) -> Vec<Self> {
        let usual = Harness::ALL.map(|harness| (harness, places.home(harness)));
        let other =
            Harness::ALL.map(|harness| (harness, places.other(harness).map(Path::to_path_buf)));
        let accounts = places.user_home.into_iter().flat_map(more_accounts);
        let homes: BTreeSet<_> = usual
            .into_iter()
            .chain(other)
            .filter_map(|(harness, home)| Some((harness, home?)))
            .chain(accounts.map(|home| (Harness::ClaudeCode, home)))
            .filter(|(_, home)| home.is_dir())
            .collect();
        let installation = |(harness, home): (Harness, PathBuf)| Self {
            harness,
            servers: places.servers(harness, &home),
            explicit_codex_home: places.codex_home == Some(home.as_path()),
            home,
        };
        homes.into_iter().map(installation).collect()
    }

    /// Puts a part in, looks how it is, or takes it out.
    pub fn handle(
        &self,
        task: Task,
        part: Part,
        programs: Programs<'_>,
    ) -> Result<Outcome, SetupError> {
        if self.harness == Harness::OpenCode {
            if programs.opencode_disabled && task != Task::Remove {
                return Ok(Outcome {
                    state: State::Disabled,
                    has_changed: false,
                    obstacle: None,
                });
            }
            return crate::opencode::handle(&self.home, task, programs.ork);
        }
        if self.harness == Harness::Kiro {
            return crate::kiro::handle(&self.home, task, programs.ork);
        }
        if (self.harness, part) == (Harness::Codex, Part::Server) {
            let codex = programs.codex.ok_or(SetupError::NoCodex)?;
            let Programs { ork, variables, .. } = programs;
            let outcome = servers::in_codex(codex, &self.home, task, ork, variables);
            return outcome.map_err(SetupError::Codex);
        }
        let path = self.file(part);
        let install = |text: &str| self.install(part, text, programs.ork);
        let remove = |text: &str| self.remove(part, text, programs.ork);
        let (state, has_changed) = match task {
            Task::Install => (State::Installed, file::change(&path, install)?),
            Task::Remove => (State::Missing, file::change(&path, remove)?),
            Task::Check if !file::would_change(&path, install)? => (State::Installed, false),
            Task::Check if file::would_change(&path, remove)? => (State::Outdated, false),
            Task::Check => (State::Missing, false),
        };
        let obstacle = self.obstacle(task, part, state, programs);
        let foreign = obstacle == Some(Obstacle::ForeignServer);
        Ok(Outcome {
            state: if foreign { State::Missing } else { state },
            has_changed,
            obstacle,
        })
    }

    fn file(&self, part: Part) -> PathBuf {
        match (part, self.harness) {
            (Part::Server, _) => self.servers.clone(),
            (Part::Hooks, Harness::ClaudeCode) => self.home.join("settings.json"),
            (Part::Hooks, _) => self.home.join("hooks.json"),
        }
    }

    fn install(&self, part: Part, text: &str, ork: &Path) -> serde_json::Result<String> {
        match part {
            Part::Hooks => hooks::install(self.harness, text, &hooks::command(self.harness, ork)),
            Part::Server => servers::install(self.harness, text, ork),
        }
    }

    fn remove(&self, part: Part, text: &str, ork: &Path) -> serde_json::Result<String> {
        match part {
            Part::Hooks => hooks::remove(self.harness, text, &hooks::command(self.harness, ork)),
            Part::Server => servers::remove(text, ork),
        }
    }

    fn obstacle(
        &self,
        task: Task,
        part: Part,
        state: State,
        programs: Programs<'_>,
    ) -> Option<Obstacle> {
        if part == Part::Hooks && state != State::Installed {
            return None;
        }
        if self.harness == Harness::Codex {
            let command = hooks::command(self.harness, programs.ork);
            return programs.codex.map_or(Some(Obstacle::Unknown), |codex| {
                trust::obstacle(codex, &self.home, self.explicit_codex_home, &command)
            });
        }
        let text = file::read(&self.file(part)).unwrap_or_default();
        let conflict = (part == Part::Server)
            .then(|| servers::foreign_obstacle(task, &text, programs.ork))
            .flatten();
        conflict.or_else(|| {
            let is_off = match part {
                Part::Hooks => hooks::is_off(self.harness, &text),
                Part::Server => servers::is_off(&text),
            };
            (state == State::Installed && is_off).then_some(Obstacle::Off)
        })
    }
}

impl Part {
    pub const ALL: [Self; 2] = [Self::Hooks, Self::Server];

    pub fn name(self) -> &'static str {
        match self {
            Self::Hooks => "hooks",
            Self::Server => "server",
        }
    }
}

impl From<FileError> for SetupError {
    fn from(error: FileError) -> Self {
        Self::File(error)
    }
}

impl fmt::Display for SetupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(error) => error.fmt(formatter),
            Self::Codex(error) => write!(formatter, "Codex {error}"),
            Self::NoCodex => formatter.write_str("there is no `codex` on the PATH to do it"),
        }
    }
}

impl error::Error for SetupError {}

/// Homes of further Claude Code accounts, which people keep beside the first one. Claude Code
/// leaves its state there; other programs have directories with such names too.
fn more_accounts(user_home: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let entries = fs::read_dir(user_home).into_iter().flatten().flatten();
    entries
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(".claude-"))
        .map(|entry| entry.path())
        .filter(|home| home.join("projects").is_dir() || home.join(".claude.json").is_file())
}

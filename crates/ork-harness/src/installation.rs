//! The places on a machine where a harness keeps its hooks.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::file::{self, FileError};
use crate::{Harness, hooks, trust};

/// What decides where to look for a harness.
pub struct Places<'a> {
    pub user_home: Option<&'a Path>,
    /// The home that `CLAUDE_CONFIG_DIR` names, which is that of one account.
    pub claude_home: Option<&'a Path>,
    /// The home that `CODEX_HOME` names.
    pub codex_home: Option<&'a Path>,
}

impl<'a> Places<'a> {
    fn usual(&self, harness: Harness) -> Option<PathBuf> {
        let name = match harness {
            Harness::ClaudeCode => ".claude",
            Harness::Codex => ".codex",
            Harness::Antigravity => ".gemini/config",
        };
        self.user_home.map(|home| home.join(name))
    }

    /// The home that a variable names, if it is not the usual one.
    pub fn other(&self, harness: Harness) -> Option<&'a Path> {
        let named = match harness {
            Harness::ClaudeCode => self.claude_home,
            Harness::Codex => self.codex_home,
            Harness::Antigravity => None,
        };
        named.filter(|home| self.usual(harness).as_deref() != Some(home))
    }
}

/// One home of a harness. Someone with two accounts can have two of them.
#[derive(Debug)]
pub struct Installation {
    pub harness: Harness,
    pub home: PathBuf,
}

/// Whether a harness will call the hook.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Installed,
    /// There is one, but it is not the one that setup would write, or the previous gate is there.
    Outdated,
    Missing,
}

/// What keeps a harness from running a hook that is installed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Obstacle {
    /// The user has not told Codex yet that they trust it, or it has changed since.
    Untrusted,
    /// It is switched off, by itself or with every other hook.
    Off,
    /// Codex did not say.
    Unknown,
}

impl Installation {
    /// Every home on the machine.
    pub fn all(places: &Places<'_>) -> Vec<Self> {
        let usual = Harness::ALL.map(|harness| (harness, places.usual(harness)));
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
        let installation = |(harness, home)| Self { harness, home };
        homes.into_iter().map(installation).collect()
    }

    /// The command that makes the harness call this program.
    pub fn command(&self, program: &Path) -> String {
        hooks::command(self.harness, program)
    }

    /// Whether the hook with this command is there.
    pub fn state(&self, command: &str) -> Result<State, FileError> {
        let path = self.file();
        if !file::would_change(&path, |text| hooks::install(self.harness, text, command))? {
            return Ok(State::Installed);
        }
        let is_there =
            file::would_change(&path, |text| hooks::remove(self.harness, text, command))?;
        Ok(if is_there {
            State::Outdated
        } else {
            State::Missing
        })
    }

    /// Puts the hook in and takes the previous gate out. Returns whether anything changed.
    pub fn install(&self, command: &str) -> Result<bool, FileError> {
        file::change(&self.file(), |text| {
            hooks::install(self.harness, text, command)
        })
    }

    /// Takes the hook out. Returns whether there was one.
    pub fn remove(&self, command: &str) -> Result<bool, FileError> {
        file::change(&self.file(), |text| {
            hooks::remove(self.harness, text, command)
        })
    }

    /// What keeps the hook with this command from running. Only Codex itself knows that about its
    /// hooks, so it needs the path of that program.
    pub fn obstacle(&self, command: &str, codex: Option<&Path>) -> Option<Obstacle> {
        if self.harness == Harness::Codex {
            return codex.map_or(Some(Obstacle::Unknown), |codex| {
                trust::obstacle(codex, &self.home, command)
            });
        }
        let text = file::read(&self.file()).unwrap_or_default();
        hooks::is_off(self.harness, &text).then_some(Obstacle::Off)
    }

    fn file(&self) -> PathBuf {
        self.home.join(match self.harness {
            Harness::ClaudeCode => "settings.json",
            Harness::Codex | Harness::Antigravity => "hooks.json",
        })
    }
}

/// Homes of further Claude Code accounts, which people keep beside the first one. Claude Code
/// leaves its state there; other programs have directories with such names too.
fn more_accounts(user_home: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let entries = fs::read_dir(user_home).into_iter().flatten().flatten();
    entries
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(".claude-"))
        .map(|entry| entry.path())
        .filter(|home| home.join("projects").is_dir() || home.join(".claude.json").is_file())
}

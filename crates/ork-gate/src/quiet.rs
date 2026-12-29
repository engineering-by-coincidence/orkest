//! An urgent request lives only as long as its lock. A reboot pause must survive a restart.

use std::fs::{self, File};
use std::io;
use std::path::PathBuf;

use ork_home::replace;
use serde::{Deserialize, Serialize};

use crate::{Gate, taken};

#[derive(Debug, Serialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
pub enum Quiet {
    Paused { total: usize, pending: Vec<String> },
    Urgent,
}

impl Quiet {
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Paused { .. } => "paused for reboot until ork gate --resume",
            Self::Urgent => "yielding to an urgent benchmark",
        }
    }
}

/// Only include information useful for picking up work. No account data or transcripts.
#[derive(Serialize, Deserialize)]
pub struct Checkpoint {
    pub harness: String,
    pub id: String,
    pub name: String,
    pub worktree: PathBuf,
    pub branch: Option<String>,
    pub focus: Option<String>,
    pub active: bool,
    pub next: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Handoff {
    pub paused: bool,
    pub since_ms: Option<u64>,
    pub sessions: Vec<Checkpoint>,
}

impl Handoff {
    pub fn pending(&self) -> Vec<String> {
        self.sessions
            .iter()
            .filter(|s| s.active && s.next.is_none())
            .map(|s| s.name.clone())
            .collect()
    }

    // An idle session needs no wake-up. Once seen working, it must explicitly check in,
    // even if it disappears before the operator checks again.
    pub fn include(&mut self, open: impl IntoIterator<Item = Checkpoint>) {
        if !self.paused {
            return;
        }
        for mut session in open {
            if let Some(existing) = self
                .sessions
                .iter_mut()
                .find(|s| s.harness == session.harness && s.id == session.id)
            {
                session.active |= existing.active;
                session.next = session.next.or_else(|| existing.next.take());
                *existing = session;
            } else {
                self.sessions.push(session);
            }
        }
    }
}

impl Gate {
    pub fn quiet(&self) -> io::Result<Option<Quiet>> {
        self.quiet_for(&self.handoff()?)
    }

    pub(super) fn quiet_for(&self, handoff: &Handoff) -> io::Result<Option<Quiet>> {
        if handoff.paused {
            return Ok(Some(Quiet::Paused {
                total: handoff.sessions.len(),
                pending: handoff.pending(),
            }));
        }
        Ok(self.reserved("urgent")?.then_some(Quiet::Urgent))
    }

    pub(super) fn reserved(&self, name: &str) -> io::Result<bool> {
        match File::open(self.directory.join(name)) {
            Ok(file) => taken(&file),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Keep this guard through both admission and execution.
    pub fn urgent(&self) -> io::Result<File> {
        let file = self.open("urgent")?;
        file.try_lock()?;
        Ok(file)
    }

    pub fn handoff(&self) -> io::Result<Handoff> {
        match fs::read(self.directory.join("handoff.json")) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Handoff::default()),
            Err(error) => Err(error),
        }
    }

    pub fn pause(&self, now: u64, sessions: Vec<Checkpoint>) -> io::Result<Handoff> {
        self.update(|handoff| {
            if !handoff.paused
                && let Some(previous) = handoff.since_ms
            {
                let archive = self.directory.join(format!("handoff-{previous}.json"));
                replace(&archive, &serde_json::to_vec(handoff)?)?;
            }
            if !handoff.paused {
                *handoff = Handoff {
                    paused: true,
                    since_ms: Some(now.max(handoff.since_ms.unwrap_or_default().saturating_add(1))),
                    sessions: Vec::new(),
                };
            }
            handoff.include(sessions);
            Ok(())
        })
    }

    pub fn resume(&self) -> io::Result<Handoff> {
        self.update(|handoff| {
            handoff.paused = false;
            Ok(())
        })
    }

    pub fn checkpoint(&self, mut session: Checkpoint, next: &str) -> io::Result<Handoff> {
        self.update(|handoff| {
            if !handoff.paused {
                return Err(io::Error::other("no reboot pause in progress"));
            }
            if next.trim().is_empty() || next.len() > 2048 || next.chars().any(char::is_control) {
                return Err(io::Error::other("give one line of up to 2048 bytes"));
            }
            session.next = Some(next.trim().to_owned());
            handoff.include([session]);
            Ok(())
        })
    }

    /// An idle or newly opened session may receive a prompt after the initial snapshot.
    pub fn observe(&self, session: Checkpoint) -> io::Result<()> {
        self.update(|handoff| {
            handoff.include([session]);
            Ok(())
        })
        .map(drop)
    }

    fn update(&self, change: impl FnOnce(&mut Handoff) -> io::Result<()>) -> io::Result<Handoff> {
        let writer = self.open("handoff-lock")?;
        writer.lock()?;
        let mut handoff = self.handoff()?;
        change(&mut handoff)?;
        replace(
            &self.directory.join("handoff.json"),
            &serde_json::to_vec(&handoff)?,
        )?;
        Ok(handoff)
    }
}

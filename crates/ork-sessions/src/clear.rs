//! Keeping a session's name across /clear, when its harness opens a new one in its place.

use std::path::Path;
use std::{fs, io};

use ork_home::replace;

use crate::{
    CLEAR, FOCUS, Gone, Session, Sessions, Sighting, State, UNLABELED, is_open, read, remove,
};

/// Seconds after /clear during which a session that has ended still waits for the one that takes
/// its place, so that mail sent in between finds it.
const CLEARED_KEPT: u64 = 60;

/// False once a session that has ended with /clear has waited too long for a new one.
pub(crate) fn is_fresh(path: &Path, now: u64) -> bool {
    let text = match fs::read_to_string(path.with_extension(CLEAR)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return true,
        Ok(text) => text,
        Err(_) => return false,
    };
    let Ok(since) = text.trim().parse::<u64>() else {
        return false;
    };
    now.saturating_sub(since) < CLEARED_KEPT
}

impl Sessions {
    /// Marks a session as cleared, so that it stays reachable until the new one takes it over.
    pub fn clear(&self, harness: &str, id: &str, now: u64) -> io::Result<bool> {
        let path = self.path(harness, id);
        let Some(mut session) = read(&path).filter(|it| is_open(&path, it, now)) else {
            return Ok(false);
        };
        remove(&path.with_extension(FOCUS))?;
        session.state = State::Idle;
        session.since = now;
        session.agents.clear();
        session.asking.clear();
        session.stops = 0;
        replace(&path.with_extension(CLEAR), now.to_string().as_bytes())?;
        replace(&path, &serde_json::to_vec(&session)?)?;
        Ok(true)
    }

    /// The session that a newly cleared one takes over, if there is a single clear choice.
    pub(crate) fn predecessor(&self, seen: &Sighting<'_>, now: u64) -> io::Result<Option<Session>> {
        let candidates = self.open(now)?.into_iter().filter(|it| {
            it.harness == seen.harness && it.process == seen.process && it.id != seen.id
        });
        match seen.harness {
            "claude-code" => {
                let candidates: Vec<_> = candidates.collect();
                let is_cleared = |it: &&Session| {
                    self.path(&it.harness, &it.id)
                        .with_extension(CLEAR)
                        .exists()
                };
                let cleared = candidates
                    .iter()
                    .filter(is_cleared)
                    .max_by_key(|it| it.since)
                    .cloned();
                if cleared.is_some() {
                    return Ok(cleared);
                }
                Ok(only_one(candidates))
            }
            "codex" => {
                let candidates: Vec<_> = candidates
                    .filter(|it| {
                        it.state != State::Working && same_directory(&it.directory, &seen.directory)
                    })
                    .collect();
                Ok(only_one(candidates))
            }
            _ => Ok(None),
        }
    }

    /// Hands over the route and any untold note of an earlier session in the same process, and
    /// removes its files.
    pub(crate) fn finish_take_over(&self, old: &Session, new: &Session) -> io::Result<()> {
        if let Some(variables) = self.route(old) {
            let _ = self.set_route(new, &variables);
        }
        if let Some(note) = self.take_note(old) {
            let _ = self.set_note(new, Some(&note));
        }
        self.end(&old.harness, &old.id).map(|_| ())
    }

    /// Forgets any cleared session of a Claude Code process that has moved on without taking it over.
    pub(crate) fn drop_cleared_in_process(
        &self,
        harness: &str,
        id: &str,
        process: u32,
    ) -> Vec<Gone> {
        if harness != "claude-code" {
            return Vec::new();
        }
        let mut dropped = Vec::new();
        for file in self.files(CLEAR).unwrap_or_default() {
            let Some(old) = read(&file.with_extension(crate::SESSION))
                .filter(|it| it.harness == harness && it.process == process && it.id != id)
            else {
                continue;
            };
            let unlabel = fs::File::create_new(file.with_extension(UNLABELED)).is_ok();
            if let Ok(Some(session)) = self.end(&old.harness, &old.id) {
                dropped.push(Gone { session, unlabel });
            }
        }
        dropped
    }
}

fn only_one(mut sessions: Vec<Session>) -> Option<Session> {
    (sessions.len() == 1).then(|| sessions.pop()).flatten()
}

fn same_directory(left: &Path, right: &Path) -> bool {
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    real(left) == real(right)
}

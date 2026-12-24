//! Keeping a session's name across /clear, when its harness opens a new one in its place.

use std::path::Path;
use std::{fs, io};

use ork_home::replace;

use crate::gone::ended_at;
use crate::{
    CLEAR, ENDED, FOCUS, KEPT, NEXT, NOTE, SESSION, Session, Sessions, Sighting, State, is_open,
    life, name, read, remove, remove_rest,
};

/// Seconds after /clear during which a session that has ended still waits for the one that takes
/// its place, so that mail sent in between finds it.
const CLEARED_KEPT: u64 = 60;
pub(crate) const CODEX_ENDED_KEPT: u64 = 24 * 60 * 60;
const HANDOVER_STEPS: usize = 8;

/// False once a session that has ended with /clear has waited too long for a new one.
/// Kiro sends no `SessionStart` at `/clear`, so a cleared Kiro session waits while its engine lives.
pub(crate) fn is_fresh(path: &Path, harness: &str, now: u64) -> bool {
    let text = match fs::read_to_string(path.with_extension(CLEAR)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return true,
        Ok(text) => text,
        Err(_) => return false,
    };
    let Ok(since) = text.trim().parse::<u64>() else {
        return false;
    };
    harness == "kiro" || now.saturating_sub(since) < CLEARED_KEPT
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

    /// Picks a session name that no other currently open session holds.
    pub(crate) fn choose_name(
        &self,
        seen: &Sighting<'_>,
        project: &str,
        predecessor: Option<&Session>,
        now: u64,
    ) -> io::Result<String> {
        let (open, own) = (self.open(now)?, crate::key(seen.harness, seen.id));
        let old = predecessor.map(Session::key);
        let preferred = predecessor.map(|it| it.name.as_str());
        Ok(name::unique(seen.id, project, preferred, |cand| {
            open.iter().any(|it| {
                it.name == cand && it.key() != own && old.as_deref() != Some(it.key().as_str())
            })
        }))
    }

    /// The session that a newly cleared one takes over, if there is a single clear choice.
    pub(crate) fn predecessor(&self, seen: &Sighting<'_>, now: u64) -> io::Result<Option<Session>> {
        let candidates = self.open(now)?.into_iter().filter(|it| {
            it.harness == seen.harness && it.process == seen.process && it.id != seen.id
        });
        let is_cleared = |it: &Session| {
            self.path(&it.harness, &it.id)
                .with_extension(CLEAR)
                .exists()
        };
        match seen.harness {
            "claude-code" | "opencode" => {
                let candidates: Vec<_> = candidates.collect();
                let cleared = candidates
                    .iter()
                    .filter(|it| is_cleared(it))
                    .max_by_key(|it| it.since)
                    .cloned();
                if cleared.is_some() {
                    return Ok(cleared);
                }
                Ok(only_one(candidates))
            }
            "kiro" => Ok(candidates.filter(is_cleared).max_by_key(|it| it.since)),
            "codex" => self.codex_predecessor(seen, candidates, now),
            _ => Ok(None),
        }
    }

    fn codex_predecessor(
        &self,
        seen: &Sighting<'_>,
        open: impl Iterator<Item = Session>,
        now: u64,
    ) -> io::Result<Option<Session>> {
        let mut candidates: Vec<_> = open
            .filter(|it| same_directory(&it.directory, &seen.directory))
            .map(|it| {
                let working = it.state == State::Working;
                (it, working)
            })
            .collect();
        for file in self.files(ENDED)? {
            let fresh = !file.with_extension(NEXT).exists()
                && ended_at(&file).is_some_and(|at| now.saturating_sub(at) < CODEX_ENDED_KEPT);
            let Some(old) = fresh.then(|| read(&file.with_extension(SESSION))).flatten() else {
                continue;
            };
            if old.harness == "codex"
                && old.process == seen.process
                && old.id != seen.id
                && life::exists(old.process)
                && same_directory(&old.directory, &seen.directory)
                && !candidates.iter().any(|(it, _)| it.id == old.id)
            {
                candidates.push((old, false));
            }
        }
        Ok((candidates.len() == 1)
            .then(|| candidates.pop())
            .flatten()
            .and_then(|(session, working)| (!working).then_some(session)))
    }

    /// Recovers a takeover whose `.next` marker was written before the new session file itself.
    pub(crate) fn claimed_take_over(&self, harness: &str, id: &str, now: u64) -> Option<Session> {
        self.files(NEXT)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|file| read(&file))
            .filter(|next| {
                next.harness == harness && next.id == id && now.saturating_sub(next.since) < KEPT
            })
            .max_by_key(|next| next.since)
    }

    /// Records the takeover and copies route and note to `new`, keeping `old`'s files until mail moves.
    pub(crate) fn begin_take_over(&self, old: &Session, new: &Session) -> io::Result<()> {
        if let Some(variables) = self.route(old) {
            let _ = self.set_route(new, &variables);
        }
        let (old_path, new_path) = (
            self.path(&old.harness, &old.id),
            self.path(&new.harness, &new.id),
        );
        let _ = fs::copy(old_path.with_extension(NOTE), new_path.with_extension(NOTE));
        replace(&old_path.with_extension(NEXT), &serde_json::to_vec(new)?)
    }

    pub fn successor(&self, old_key: &str, now: u64) -> Option<Session> {
        read(&self.directory.join(old_key).with_extension(NEXT))
            .filter(|next| now.saturating_sub(next.since) < KEPT)
    }

    pub fn pending_handovers(&self, now: u64) -> Vec<(String, String)> {
        let mut pending: Vec<_> = self
            .files(NEXT)
            .unwrap_or_default()
            .into_iter()
            .filter(|file| file.with_extension(SESSION).exists())
            .filter_map(|file| {
                let old_key = file.file_stem()?.to_str()?.to_owned();
                let (since, end_key) = self.final_successor(&old_key, now)?;
                Some((since, old_key, end_key))
            })
            .collect();
        pending.sort();
        pending
            .into_iter()
            .map(|(_, old_key, end_key)| (old_key, end_key))
            .collect()
    }

    fn final_successor(&self, old_key: &str, now: u64) -> Option<(u64, String)> {
        let first = self.successor(old_key, now)?;
        let since = first.since;
        let mut target = first.key();
        for _ in 1..HANDOVER_STEPS {
            let Some(further) = self.successor(&target, now) else {
                break;
            };
            let next_key = further.key();
            if next_key == target || next_key == old_key {
                break;
            }
            target = next_key;
        }
        (target != old_key).then_some((since, target))
    }

    pub fn finish_handover(&self, old_key: &str) -> io::Result<()> {
        let path = self.directory.join(old_key).with_extension(SESSION);
        remove(&path)?;
        remove_rest(&path)
    }

    /// Forgets any cleared session of a Claude Code process that has moved on without taking it over.
    pub(crate) fn mark_cleared_in_process(
        &self,
        harness: &str,
        id: &str,
        process: u32,
        now: u64,
    ) -> bool {
        if !matches!(harness, "claude-code" | "opencode" | "kiro") {
            return false;
        }
        let mut marked = false;
        for file in self.files(CLEAR).unwrap_or_default() {
            if !file.with_extension(NEXT).exists()
                && read(&file.with_extension(SESSION))
                    .is_some_and(|s| s.harness == harness && s.process == process && s.id != id)
            {
                let _ = replace(&file.with_extension(ENDED), now.to_string().as_bytes());
                marked = true;
            }
        }
        marked
    }
}

fn only_one(mut sessions: Vec<Session>) -> Option<Session> {
    (sessions.len() == 1).then(|| sessions.pop()).flatten()
}

fn same_directory(left: &Path, right: &Path) -> bool {
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    real(left) == real(right)
}

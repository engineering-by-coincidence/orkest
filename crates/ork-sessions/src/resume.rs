//! A Claude Code restart can omit the model and effort until the first prompt.

use std::fs;
use std::path::{Path, PathBuf};

use ork_home::replace;
use serde::{Deserialize, Serialize};

use crate::{CLEAR, Effort, NEXT, Session, Sessions, Sighting, read, remove};

pub(crate) const HINT: &str = "resume";
const GRACE: u64 = 10 * 60;

#[derive(Serialize, Deserialize)]
struct Hint {
    at: u64,
    id: String,
    account: String,
    home: Option<PathBuf>,
    model: Option<String>,
    effort: Option<String>,
}

impl Hint {
    fn from_session(session: &Session, at: u64) -> Option<Self> {
        // A credential variable's name cannot distinguish two different values.
        if session.harness != "claude-code"
            || !Path::new(&session.account).is_absolute()
            || (session.model.is_none() && session.effort.is_none())
        {
            return None;
        }
        Some(Self {
            at,
            id: session.id.clone(),
            account: session.account.clone(),
            home: session.home.clone(),
            model: session.model.clone(),
            effort: session.effort.clone(),
        })
    }

    fn load(path: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    fn recent(&self, now: u64) -> bool {
        now.checked_sub(self.at).is_some_and(|age| age < GRACE)
    }
}

pub(crate) fn remember(path: &Path, session: &Session, at: u64) {
    if let Some(hint) = Hint::from_session(session, at)
        && let Ok(bytes) = serde_json::to_vec(&hint)
    {
        let _ = replace(&path.with_extension(HINT), &bytes);
    }
}

pub(crate) fn remember_killed(path: &Path, session: &Session, ended: Option<u64>) {
    if ended.is_none() && !path.with_extension(CLEAR).exists() {
        remember(path, session, session.since);
    }
}

pub(crate) fn sweep(sessions: &Sessions, now: u64) {
    for path in sessions.files(HINT).unwrap_or_default() {
        if !Hint::load(&path).is_some_and(|hint| hint.recent(now)) {
            let _ = remove(&path);
        }
    }
}

fn last(path: &Path, seen: &Sighting<'_>, now: u64) -> Option<Hint> {
    if path.with_extension(CLEAR).exists() || path.with_extension(NEXT).exists() {
        return None;
    }
    let hint = Hint::load(&path.with_extension(HINT)).or_else(|| {
        // Killed without SessionEnd, not yet pruned. Only trust a recent state change.
        let dead = read(path)?;
        Hint::from_session(&dead, dead.since)
    })?;
    (hint.recent(now)
        && hint.id == seen.id
        && hint.home == seen.home
        && hint.account == seen.account
        && seen
            .model
            .as_ref()
            .is_none_or(|model| Some(model) == hint.model.as_ref()))
    .then_some(hint)
}

pub(crate) fn settings(
    seen: &mut Sighting<'_>,
    prior: Option<&Session>,
    path: &Path,
    now: u64,
) -> (Option<String>, Option<String>) {
    let resume = seen.harness == "claude-code" && seen.is_resume;
    let hint = if resume && prior.is_none() {
        last(path, seen, now)
    } else {
        None
    };
    let prior = prior.filter(|p| !resume || (p.account == seen.account && p.home == seen.home));
    let model = seen
        .model
        .take()
        .or_else(|| prior.and_then(|it| it.model.clone()))
        .or_else(|| hint.as_ref().and_then(|it| it.model.clone()));
    let effort = match seen.effort {
        Effort::Unchanged => prior
            .and_then(|it| it.effort.clone())
            .or_else(|| hint?.effort),
        Effort::Default => None,
        Effort::Named(effort) => Some(effort.to_owned()),
    };
    (model, effort)
}

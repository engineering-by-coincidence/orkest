//! Sessions that have ended or were left behind when their process died.

use std::path::{Path, PathBuf};
use std::{fs, io};

use ork_home::{at, beside, replace};

use crate::clear::{self, CODEX_ENDED_KEPT};
use crate::{
    BEHIND, CLEAR, ENDED, FOCUS, KEPT, NEXT, NOTE, ROUTE, SESSION, Session, Sessions, State,
    UNLABELED, life, resume,
};

/// A session whose files were removed because it had ended or died.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Gone {
    pub session: Session,
    /// True when no earlier caller had claimed the one Herdr label-clear attempt for it.
    pub unlabel: bool,
}

pub(crate) fn is_open(path: &Path, session: &Session, now: u64) -> bool {
    // A lock that is held says nothing when the process has ended. The session was opened again then.
    let is_locked = session.lock.as_deref().and_then(life::is_locked);
    now.saturating_sub(session.since) < KEPT
        && !path.with_extension(ENDED).exists()
        && !path.with_extension(NEXT).exists()
        && clear::is_fresh(path, &session.harness, now)
        && life::exists(session.process)
        && is_locked != Some(false)
}

/// What the hooks of a session have written, whether it is still open or not.
pub(crate) fn read(path: &Path) -> Option<Session> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// An open session, with what its agent says.
pub(crate) fn open(path: &Path, now: u64) -> Option<Session> {
    let mut session = read(path).filter(|session| is_open(path, session, now))?;
    if session.state == State::Working
        && session.turn_marker.as_ref().and_then(life::has_turn_marker) == Some(false)
    {
        session.state = State::Interrupted;
        session.asking.clear();
    }
    session.focus = fs::read_to_string(path.with_extension(FOCUS)).ok();
    Some(session)
}

/// Removes a file that may be gone already.
pub(crate) fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(at(path, &error)),
        _ => Ok(()),
    }
}

/// Removes the side files of a session without touching its `SESSION` record.
pub(crate) fn remove_rest(path: &Path) -> io::Result<()> {
    [FOCUS, ROUTE, NOTE, CLEAR, ENDED, UNLABELED, BEHIND]
        .into_iter()
        .try_for_each(|kind| remove(&path.with_extension(kind)))
}

fn ended_state(path: &Path) -> Option<(u64, &'static str)> {
    let text = fs::read_to_string(path.with_extension(ENDED)).ok()?;
    let mut parts = text.split_whitespace();
    let at = parts.next()?.parse().ok()?;
    let tag = match parts.next() {
        Some("done") => "done",
        Some("herdr") => "herdr",
        _ => "",
    };
    Some((at, tag))
}

pub(crate) fn ended_at(path: &Path) -> Option<u64> {
    ended_state(path).map(|(at, _)| at)
}

pub(crate) fn clear_markers(path: &Path, reset: bool) {
    let kinds: &[&str] = if reset {
        &[CLEAR, FOCUS, ENDED, NEXT, UNLABELED, BEHIND, resume::HINT]
    } else {
        &[CLEAR]
    };
    for kind in kinds {
        let _ = remove(&path.with_extension(kind));
    }
}

fn kept_ended_codex(session: &Session, at: Option<u64>, now: u64) -> bool {
    session.harness == "codex"
        && at.is_some_and(|at| now.saturating_sub(at) < CODEX_ENDED_KEPT)
        && life::exists(session.process)
}

/// True while a session is marked as ended at this time, and neither done with nor taken over.
fn is_still_ended(path: &Path, at: u64) -> bool {
    !path.with_extension(NEXT).exists()
        && ended_state(path).is_some_and(|(it, tag)| it == at && tag != "done")
}

impl Sessions {
    /// Marks a session as ended while keeping its record until unread-mail notices and labels are
    /// handled.
    pub fn mark_ended(
        &self,
        harness: &str,
        id: &str,
        now: u64,
        in_herdr: bool,
    ) -> io::Result<Option<Session>> {
        let path = self.path(harness, id);
        if path.with_extension(NEXT).exists() {
            return Ok(None);
        }
        let Some(session) = read(&path) else {
            return Ok(None);
        };
        let _ = remove(&path.with_extension(FOCUS));
        if !path.with_extension(ENDED).exists() {
            let content = if in_herdr {
                format!("{now} herdr")
            } else {
                now.to_string()
            };
            replace(&path.with_extension(ENDED), content.as_bytes())?;
            resume::remember(&path, &session, now);
        }
        Ok(Some(session))
    }

    /// Finishes retiring an ended session after any unread-mail notices and Herdr labels have been
    /// handled, only if its `.ended` marker still matches `seen_at`.
    pub fn finish_ended(&self, harness: &str, id: &str, seen_at: u64, now: u64) -> io::Result<()> {
        let path = self.path(harness, id);
        if !is_still_ended(&path, seen_at) {
            return Ok(());
        }
        if read(&path).is_some_and(|it| kept_ended_codex(&it, Some(seen_at), now)) {
            for kind in [FOCUS, ROUTE, NOTE, CLEAR, BEHIND] {
                remove(&path.with_extension(kind))?;
            }
            if is_still_ended(&path, seen_at) {
                let done = format!("{seen_at} done");
                replace(&path.with_extension(ENDED), done.as_bytes())?;
            }
            return Ok(());
        }
        // It can be resumed in this moment. Under a name of its own nobody else replaces the file.
        let aside = beside(&path);
        if fs::rename(&path, &aside).is_ok() && !is_still_ended(&path, seen_at) {
            let _ = fs::hard_link(&aside, &path);
            return remove(&aside);
        }
        remove(&aside)?;
        remove_rest(&path)
    }

    /// The sessions on file that are no longer open and still have notices or labels to retire.
    /// Their files stay until retired or pruned, so looking changes nothing in the store.
    pub fn gone(&self, now: u64) -> Vec<(Session, Option<u64>, bool)> {
        self.files(SESSION)
            .unwrap_or_default()
            .into_iter()
            .filter(|path| !path.with_extension(NEXT).exists())
            .filter_map(|path| {
                let state = ended_state(&path);
                if matches!(state, Some((_, "done"))) {
                    return None;
                }
                let session = read(&path).filter(|session| !is_open(&path, session, now))?;
                let (at, needs_herdr) = match state {
                    Some((at, tag)) => (Some(at), tag == "herdr"),
                    None => (None, true),
                };
                Some((session, at, needs_herdr))
            })
            .collect()
    }

    /// Claims the single attempt to remove a gone session's Herdr labels while its file is still
    /// on disk.
    pub fn claim_unlabel(&self, harness: &str, id: &str) -> bool {
        let path = self.path(harness, id);
        if !path.exists() {
            return false;
        }
        let marker = path.with_extension(UNLABELED);
        if fs::File::create_new(&marker).is_err() {
            return false;
        }
        if !path.exists() {
            let _ = remove(&marker);
            return false;
        }
        true
    }

    /// Removes what the sessions left behind that could not say goodbye, and returns them.
    pub(crate) fn prune(
        &self,
        now: u64,
        can_forget: &mut impl FnMut(&Session, Option<u64>) -> bool,
    ) -> Vec<Gone> {
        let is_gone = |path: &&PathBuf| open(path, now).is_none();
        let sessions = self.files(SESSION).unwrap_or_default();
        let mut removed = Vec::new();
        for path in sessions.iter().filter(is_gone) {
            if path.with_extension(NEXT).exists() {
                continue;
            }
            let state = ended_state(path);
            let at = state.map(|(at, _)| at);
            let is_retired = matches!(state, Some((_, "done")));
            let Some(candidate) = read(path) else {
                continue;
            };
            if kept_ended_codex(&candidate, at, now) || (!is_retired && !can_forget(&candidate, at))
            {
                continue;
            }
            // Its session may be opened again in this moment, and the file is a new one then. Under a
            // name of its own nobody else replaces it, so what is in it now is certain.
            let aside = beside(path);
            if fs::rename(path, &aside).is_err() {
                continue;
            }
            if open(&aside, now).is_some() {
                let _ = fs::hard_link(&aside, path);
            } else if let Some(session) = read(&aside) {
                resume::remember_killed(path, &session, at);
                let unlabel =
                    !is_retired && fs::File::create_new(path.with_extension(UNLABELED)).is_ok();
                removed.push(Gone { session, unlabel });
            }
            let _ = fs::remove_file(aside);
        }
        self.sweep_orphans(now);
        removed
    }

    fn sweep_orphans(&self, now: u64) {
        resume::sweep(self, now);
        let all = [FOCUS, ROUTE, NOTE, CLEAR, ENDED, UNLABELED, BEHIND, NEXT]
            .into_iter()
            .flat_map(|k| {
                self.files(k)
                    .unwrap_or_default()
                    .into_iter()
                    .map(move |p| (k, p))
            });
        for (kind, path) in all {
            let live_next = kind == NEXT
                && path
                    .file_stem()
                    .and_then(|it| it.to_str())
                    .is_some_and(|key| self.successor(key, now).is_some());
            if !live_next && !path.with_extension(SESSION).exists() {
                let _ = fs::remove_file(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::thread;

    use crate::{Effort, Sessions, Sighting, State, SubAgents};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn sighting(id: &str, lock: Option<PathBuf>) -> Sighting<'_> {
        Sighting {
            harness: "antigravity",
            id,
            home: None,
            account: "/u/.gemini".into(),
            model: None,
            effort: Effort::Unchanged,
            directory: PathBuf::from("/"),
            state: State::Working,
            sub_agents: SubAgents::Keep,
            is_done: false,
            is_clear: false,
            is_resume: false,
            process: std::process::id(),
            lock,
            turn_marker: None,
            transcript: None,
        }
    }

    fn temp_root() -> PathBuf {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ork-gone-{}-{n}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn unlabeling_a_gone_session_is_claimed_at_most_once_and_resets_on_resume() {
        let root = temp_root();
        let lock_path = root.join("dead.lock");
        let lock = File::create(&lock_path).unwrap();
        lock.lock().unwrap();

        let sessions = Sessions::new(&root);
        assert!(!sessions.claim_unlabel("antigravity", "dead"));
        sessions
            .record(sighting("dead", Some(lock_path.clone())), 100)
            .unwrap();
        drop(lock);

        let winners: usize = thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| usize::from(sessions.claim_unlabel("antigravity", "dead"))))
                .collect();
            handles.into_iter().map(|it| it.join().unwrap()).sum()
        });
        assert_eq!(winners, 1);
        assert!(!sessions.claim_unlabel("antigravity", "dead"));

        // When a later session prunes `dead`, it sees the attempt was already claimed.
        let recorded = sessions.record(sighting("other", None), 101).unwrap();
        assert_eq!(recorded.gone.len(), 1);
        assert_eq!(recorded.gone[0].session.id, "dead");
        assert!(!recorded.gone[0].unlabel);

        // Resuming `dead` later gives its new lifetime a fresh single attempt, including via prune.
        let lock = File::create(&lock_path).unwrap();
        lock.lock().unwrap();
        sessions
            .record(sighting("dead", Some(lock_path)), 102)
            .unwrap();
        drop(lock);
        let pruned = sessions.record(sighting("third", None), 103).unwrap();
        let dead = pruned
            .gone
            .iter()
            .find(|it| it.session.id == "dead")
            .unwrap();
        assert!(dead.unlabel);
        assert_eq!(fs::read_dir(root.join("sessions")).unwrap().count(), 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn finish_ended_removes_nothing_when_ended_marker_is_missing_or_has_another_time() {
        let root = temp_root();
        let s = Sessions::new(&root);

        let recorded = s.record(sighting("resumed", None), 100).unwrap();
        s.set_focus(&recorded.session, "in progress").unwrap();
        s.mark_ended("antigravity", "resumed", 100, false).unwrap();
        assert_eq!(s.gone(100).len(), 1);

        // Resumed between `gone` and `finish_ended`: `.ended` is gone, so `finish_ended` keeps it.
        let again = s.record(sighting("resumed", None), 101).unwrap();
        s.set_focus(&again.session, "back at work").unwrap();
        s.finish_ended("antigravity", "resumed", 100, 101).unwrap();
        let kept = s.get("antigravity", "resumed", 101).unwrap();
        assert_eq!(kept.focus.as_deref(), Some("back at work"));

        // Ended again at a newer timestamp: stale `seen_at` leaves the new `.ended` untouched.
        s.mark_ended("antigravity", "resumed", 105, true).unwrap();
        s.finish_ended("antigravity", "resumed", 100, 105).unwrap();
        let pending = s.gone(105);
        assert_eq!(pending.len(), 1);
        assert_eq!((pending[0].1, pending[0].2), (Some(105), true));

        // Matching `seen_at` removes the ended record.
        s.finish_ended("antigravity", "resumed", 105, 105).unwrap();
        assert_eq!(s.gone(105).len(), 0);
        assert!(s.get("antigravity", "resumed", 105).is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn remove_rest_clears_every_side_file_and_leaves_a_new_session_record_alone() {
        let root = temp_root();
        let sides = [
            "focus", "route", "note", "clear", "ended", "unlabeled", "behind",
        ];
        let path = root.join("fresh.json");
        fs::write(&path, "json").unwrap();
        for ext in sides {
            fs::write(path.with_extension(ext), ext).unwrap();
        }
        super::remove_rest(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "json");
        assert!(sides.iter().all(|e| !path.with_extension(e).exists()));
        let _ = fs::remove_dir_all(&root);
    }
}

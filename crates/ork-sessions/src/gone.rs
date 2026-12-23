//! Sessions that have ended or were left behind when their process died.

use std::path::PathBuf;
use std::{fs, io};

use ork_home::beside;

use crate::{
    CLEAR, FOCUS, KINDS, NOTE, ROUTE, SESSION, Session, Sessions, UNLABELED, is_open, open, read,
    remove,
};

/// A session whose files were removed because it had ended or died.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Gone {
    pub session: Session,
    /// True when no earlier caller had claimed the one Herdr label-clear attempt for it.
    pub unlabel: bool,
}

impl Sessions {
    /// Forgets a session that has ended, and returns what was on file for it.
    pub fn end(&self, harness: &str, id: &str) -> io::Result<Option<Session>> {
        let path = self.path(harness, id);
        let aside = beside(&path);
        let ended = match fs::rename(&path, &aside) {
            Ok(()) => {
                let session = read(&aside);
                let _ = remove(&aside);
                session
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(ork_home::at(&path, &error)),
        };
        let mut files = KINDS.iter().map(|kind| path.with_extension(kind));
        files.try_for_each(|file| remove(&file))?;
        Ok(ended)
    }

    /// The sessions on file that are no longer open. Their files stay until the next session is
    /// recorded, so looking changes nothing in the store.
    pub fn gone(&self, now: u64) -> Vec<Session> {
        self.files(SESSION)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|path| read(&path).filter(|session| !is_open(&path, session, now)))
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
    pub(crate) fn prune(&self, now: u64) -> Vec<Gone> {
        let is_gone = |path: &&PathBuf| open(path, now).is_none();
        let sessions = self.files(SESSION).unwrap_or_default();
        let mut removed = Vec::new();
        for path in sessions.iter().filter(is_gone) {
            // Its session may be opened again in this moment, and the file is a new one then. Under a
            // name of its own nobody else replaces it, so what is in it now is certain.
            let aside = beside(path);
            if fs::rename(path, &aside).is_err() {
                continue;
            }
            if open(&aside, now).is_some() {
                let _ = fs::hard_link(&aside, path);
            } else if let Some(session) = read(&aside) {
                let unlabel = fs::File::create_new(path.with_extension(UNLABELED)).is_ok();
                removed.push(Gone { session, unlabel });
            }
            let _ = fs::remove_file(aside);
        }
        let others =
            [FOCUS, ROUTE, NOTE, CLEAR, UNLABELED].map(|kind| self.files(kind).unwrap_or_default());
        for path in others.concat() {
            if !path.with_extension(SESSION).exists() {
                let _ = fs::remove_file(path);
            }
        }
        removed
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
            process: std::process::id(),
            lock,
        }
    }

    #[test]
    fn unlabeling_a_gone_session_is_claimed_at_most_once_and_resets_on_resume() {
        let root = std::env::temp_dir().join(format!(
            "ork-gone-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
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
}

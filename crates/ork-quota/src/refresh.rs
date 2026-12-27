//! Background single-account refreshes triggered while an agent works in Herdr.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

use ork_harness::usage::Usage;
use ork_home::{create_private, replace};
use rustix::io::Errno;
use rustix::process::{Pid, test_kill_process};

use crate::{Account, Quota, Saved};

/// Seconds after which a working session's account reading is renewed in the background.
pub const SESSION_REFRESH_AGE: u64 = 600;

/// Seconds during which a freshly spawned background process blocks another from starting before it
/// acquires its own file lock.
const STARTING_GRACE: u64 = 10;

impl Quota {
    /// True when the saved reading for this account is missing or at least ten minutes old.
    pub fn needs_background_refresh(&self, harness: &str, account: &str, now: u64) -> bool {
        let known = self.load();
        let Some(found) = known
            .iter()
            .find(|it| it.account.harness == harness && it.account.account == account)
        else {
            return true;
        };
        stale(found, now)
    }

    /// Starts at most one detached background refresh for `(harness, account)` across concurrent
    /// hooks. `start` returns the spawned process id.
    pub fn spawn_refresh(
        &self,
        harness: &str,
        account: &str,
        now: u64,
        start: impl FnOnce() -> io::Result<u32>,
    ) {
        if !self.needs_background_refresh(harness, account, now) {
            return;
        }
        let _ = create_private(&self.directory);
        let Ok(spawn_guard) = open_lock(&self.directory.join("spawn.lock")) else {
            return;
        };
        if spawn_guard.lock().is_err() {
            return;
        }
        if !self.needs_background_refresh(harness, account, now) {
            return;
        }
        let tag = refresh_tag(harness, account);
        let lock_path = self.directory.join(format!("{tag}.lock"));
        let pid_path = self.directory.join(format!("{tag}.pid"));
        if is_locked(&lock_path) || is_starting(&pid_path, now) {
            return;
        }
        if let Ok(pid) = start() {
            let _ = replace(&pid_path, format!("{pid} {now}").as_bytes());
        }
    }

    /// When the saved reading of this account was made, if the labels in Herdr do not show it yet.
    pub fn read_since_labels(&self, harness: &str, account: &str) -> Option<u64> {
        let known = self.load();
        let read = known
            .iter()
            .find(|it| it.account.harness == harness && it.account.account == account)?
            .read?;
        let shown = fs::read_to_string(self.labels_file(harness, account)).ok();
        (shown.and_then(|it| it.parse().ok()) != Some(read)).then_some(read)
    }

    /// Notes which reading of this account the labels in Herdr show.
    pub fn note_labels(&self, harness: &str, account: &str, read: u64) {
        let _ = replace(
            &self.labels_file(harness, account),
            read.to_string().as_bytes(),
        );
    }

    fn labels_file(&self, harness: &str, account: &str) -> PathBuf {
        self.directory
            .join(format!("{}.labels", refresh_tag(harness, account)))
    }

    /// Refreshes one account in isolation and merges its reading into `readings.json` without
    /// dropping any other saved account. Returns true when a probe ran.
    pub fn refresh_one(
        &self,
        account: &Account,
        now: impl Fn() -> u64,
        ask: impl FnOnce(&Account) -> Result<Usage, String>,
    ) -> bool {
        let _ = create_private(&self.directory);
        let tag = refresh_tag(&account.harness, &account.account);
        let lock_path = self.directory.join(format!("{tag}.lock"));
        let pid_path = self.directory.join(format!("{tag}.pid"));
        let Ok(guard) = open_lock(&lock_path) else {
            return false;
        };
        if guard.try_lock().is_err() {
            return false;
        }
        let _ = fs::remove_file(&pid_path);
        self.ask_one(account, stale, now, ask).1
    }
}

fn stale(saved: &Saved, now: u64) -> bool {
    let last = if saved.problem.is_some() {
        saved.tried
    } else {
        saved.tried.into_iter().chain(saved.read).min()
    };
    last.is_none_or(|time| now.saturating_sub(time) >= SESSION_REFRESH_AGE)
}

fn open_lock(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

fn is_locked(path: &Path) -> bool {
    File::open(path).is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
}

fn is_starting(path: &Path, now: u64) -> bool {
    let Ok(text) = fs::read_to_string(path) else {
        return false;
    };
    let mut parts = text.split_whitespace();
    let Some(pid) = parts.next().and_then(|it| it.parse::<u32>().ok()) else {
        return false;
    };
    let Some(started) = parts.next().and_then(|it| it.parse::<u64>().ok()) else {
        return false;
    };
    now.saturating_sub(started) < STARTING_GRACE && process_exists(pid)
}

fn process_exists(process: u32) -> bool {
    let process = i32::try_from(process).ok().and_then(Pid::from_raw);
    process.is_some_and(|process| test_kill_process(process) != Err(Errno::SRCH))
}

fn refresh_tag(harness: &str, account: &str) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in harness.bytes().chain([0]).chain(account.bytes()) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("refresh-{hash:016x}")
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::stale;
    use crate::{Account, Mode, Quota, Saved};
    use ork_harness::usage::{Pool, Usage, Window};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    #[test]
    fn ten_minute_staleness_checks_both_read_and_failed_attempts() {
        let mut saved = Saved {
            account: Account {
                harness: "claude-code".into(),
                account: "/u/.claude".into(),
                name: "Claude Code".into(),
                key_hash: None,
            },
            key_hash: None,
            tried: Some(1000),
            read: Some(1000),
            problem: None,
            usage: Usage::default(),
        };
        assert!(!stale(&saved, 1599));
        assert!(stale(&saved, 1600));

        // A recent failed attempt suppresses immediate retries even if the last good read is old.
        saved.problem = Some("offline".into());
        saved.tried = Some(1595);
        assert!(!stale(&saved, 1600));
        assert!(stale(&saved, 2195));
    }

    #[test]
    fn single_account_reads_and_refreshes_keep_other_accounts_intact() {
        let home = std::env::temp_dir().join(format!(
            "ork-quota-one-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let quota = Quota::new(&home);
        let first = Account {
            harness: "claude-code".into(),
            account: "/u/.claude".into(),
            name: "Claude Code".into(),
            key_hash: None,
        };
        let second = Account {
            harness: "codex".into(),
            account: "/u/.codex".into(),
            name: "Codex".into(),
            key_hash: None,
        };
        let usage = |left: f64| Usage {
            pools: vec![Pool {
                name: None,
                windows: vec![Window {
                    name: "5h".into(),
                    minutes: Some(300),
                    left,
                    resets: None,
                }],
            }],
            ..Usage::default()
        };

        let r1 = quota.read_one(&first, || 100, |_| Ok(usage(80.0)));
        assert_eq!(r1.read, Some(100));
        assert!(!quota.refresh_one(&first, || 500, |_| Ok(usage(70.0))));
        assert!(quota.refresh_one(&second, || 500, |_| Ok(usage(60.0))));
        assert!(quota.refresh_one(&first, || 700, |_| Ok(usage(50.0))));

        let cached = quota.read(
            &[first, second],
            Mode::Cached,
            || 700,
            |_| Err("not called".into()),
        );
        assert_eq!(cached.accounts[0].read, Some(700));
        assert_eq!(cached.accounts[0].pools[0].windows[0].allowance.left, 50.0);
        assert_eq!(cached.accounts[1].read, Some(500));
        assert_eq!(cached.accounts[1].pools[0].windows[0].allowance.left, 60.0);
        let _ = fs::remove_dir_all(&home);
    }
}

//! The quota store. It owns freshness, locking and pace, and knows no CLI protocol.

mod reading;
mod refresh;

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::{io, thread};

use ork_harness::usage::Usage;
use ork_home::{create_private, replace};
use serde::{Deserialize, Serialize};

pub use reading::{Exhausted, ForModel, ModelWindow, PaceNote, Pool, Reading, Window, pace};
pub use refresh::SESSION_REFRESH_AGE;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Account {
    pub harness: String,
    pub account: String,
    pub name: String,
    #[serde(skip)]
    pub key_hash: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Due,
    Refresh,
    Cached,
}

#[derive(Serialize)]
pub struct Report {
    pub accounts: Vec<Reading>,
    /// A cache failure never hides the answers that were obtained.
    #[serde(skip)]
    pub problem: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Saved {
    account: Account,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key_hash: Option<String>,
    tried: Option<u64>,
    read: Option<u64>,
    problem: Option<String>,
    usage: Usage,
}

pub struct Quota {
    directory: PathBuf,
}

impl Quota {
    pub fn new(home: &Path) -> Self {
        Self {
            directory: home.join("quota"),
        }
    }

    /// Waits for other readers before checking freshness. The clock is read after the wait,
    /// and each successful answer is dated when it arrives, rather than when it was requested.
    pub fn read(
        &self,
        accounts: &[Account],
        mode: Mode,
        now: impl Fn() -> u64 + Sync,
        ask: impl Fn(&Account) -> Result<Usage, String> + Sync,
    ) -> Report {
        let (lock, mut problem) = if mode == Mode::Cached {
            (None, None)
        } else {
            match self.lock() {
                Ok(lock) => (Some(lock), None),
                Err(error) => (None, Some(format!("quota cache: {error}"))),
            }
        };
        let known = self.load();
        let mut readings: Vec<_> = accounts
            .iter()
            .map(|account| saved(account, &known))
            .collect();
        if mode != Mode::Cached {
            refresh(&mut readings, mode, &now, &ask);
        }
        if mode != Mode::Cached && lock.is_some() {
            problem = self
                .save(&readings)
                .err()
                .map(|error| format!("quota cache: {error}"));
        }

        Report {
            accounts: readings.iter().map(Reading::from).collect(),
            problem,
        }
    }

    /// Reads one account, asking it only when its saved reading is due, without dropping the saved
    /// readings of other accounts.
    pub fn read_one(
        &self,
        account: &Account,
        now: impl Fn() -> u64,
        ask: impl FnOnce(&Account) -> Result<Usage, String>,
    ) -> Reading {
        self.ask_one(account, due, now, ask).0
    }

    /// What is currently on file for one account and model, without locking or asking any CLI.
    pub fn cached_for_model(
        &self,
        harness: &str,
        account: &str,
        model: Option<&str>,
    ) -> Option<ForModel> {
        let known = self.load();
        let found = known
            .iter()
            .find(|it| it.account.harness == harness && it.account.account == account)?;
        Reading::from(found).for_model(model)
    }

    /// Asks a single account when `should_ask` says so under the store lock, merging its reading
    /// into `readings.json` while keeping the saved readings of every other account.
    pub(crate) fn ask_one(
        &self,
        account: &Account,
        should_ask: impl FnOnce(&Saved, u64) -> bool,
        now: impl Fn() -> u64,
        ask: impl FnOnce(&Account) -> Result<Usage, String>,
    ) -> (Reading, bool) {
        let lock = self.lock().ok();
        let mut known = self.load();
        let mut entry = saved(account, &known);
        let ran = should_ask(&entry, now());
        if ran {
            entry.record(ask(&entry.account), now());
            if let Some(existing) = known.iter_mut().find(|it| same_account(it, account)) {
                existing.clone_from(&entry);
            } else {
                known.push(entry.clone());
            }
            if lock.is_some() {
                let _ = self.save(&known);
            }
        }
        (Reading::from(&entry), ran)
    }

    fn save(&self, readings: &[Saved]) -> io::Result<()> {
        let bytes = serde_json::to_vec(readings).map_err(io::Error::other)?;
        replace(&self.directory.join("readings.json"), &bytes)
    }

    fn load(&self) -> Vec<Saved> {
        let content = fs::read(self.directory.join("readings.json")).unwrap_or_default();
        serde_json::from_slice(&content).unwrap_or_default()
    }

    fn lock(&self) -> io::Result<File> {
        let _ = create_private(&self.directory);
        let path = self.directory.join("lock");
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .or_else(|refused| File::open(&path).map_err(|_| refused))?;
        lock.lock()?;
        Ok(lock)
    }
}

/// Short digest of an API key so a saved balance counts only for the key that read it.
pub fn key_hash(key: &str) -> String {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    for byte in key.bytes() {
        h = (h ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    format!("{:016x}", h ^ (h >> 31))
}

fn same_account(s: &Saved, a: &Account) -> bool {
    s.account.harness == a.harness && s.account.account == a.account && s.key_hash == a.key_hash
}

fn saved(account: &Account, known: &[Saved]) -> Saved {
    let previous = known.iter().find(|saved| same_account(saved, account));
    Saved {
        account: account.clone(),
        key_hash: account.key_hash.clone(),
        tried: previous.and_then(|it| it.tried),
        read: previous.and_then(|it| it.read),
        problem: previous.map_or_else(|| Some("not read yet".to_owned()), |it| it.problem.clone()),
        usage: previous.map_or_default(|it| it.usage.clone()),
    }
}

fn refresh(
    readings: &mut [Saved],
    mode: Mode,
    now: &(impl Fn() -> u64 + Sync),
    ask: &(impl Fn(&Account) -> Result<Usage, String> + Sync),
) {
    let time = now();
    thread::scope(|scope| {
        let asked: Vec<_> = readings
            .iter_mut()
            .filter(|reading| mode == Mode::Refresh || due(reading, time))
            .map(|reading| {
                scope.spawn(move || {
                    reading.record(ask(&reading.account), now());
                })
            })
            .collect();
        for answer in asked {
            let _ = answer.join();
        }
    });
}

impl Saved {
    fn record(&mut self, answer: Result<Usage, String>, now: u64) {
        self.tried = Some(now);
        match answer {
            Ok(usage) => {
                self.usage = usage;
                self.read = self.tried;
                self.problem = None;
            }
            Err(problem) => self.problem = Some(problem),
        }
    }
}

fn due(reading: &Saved, now: u64) -> bool {
    let Some(tried) = reading.tried else {
        return true;
    };
    let age = now.saturating_sub(tried);
    // While the keychain of a Mac is locked, every attempt opens windows that ask for a password.
    if reading.problem.is_some() {
        return age >= 600;
    }
    let interval = if reading.account.harness == "antigravity" {
        600
    } else {
        180
    };
    if age >= interval {
        return true;
    }
    let reset = reading
        .usage
        .pools
        .iter()
        .flat_map(|pool| &pool.windows)
        .filter_map(|window| window.resets)
        .chain(reading.usage.credits.as_ref().and_then(|it| it.resets))
        .any(|reset| {
            reading
                .read
                .is_some_and(|read| reset > read && reset <= now)
        });
    age >= 60 && reset
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::{Account, Mode, Quota, Saved, due};
    use ork_harness::usage::{Pool, Usage, Window};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    #[test]
    fn readings_saved_before_parts_and_banked_resets_load_without_error() {
        let home = std::env::temp_dir().join(format!(
            "ork-quota-legacy-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let dir = home.join("quota");
        fs::create_dir_all(&dir).unwrap();
        let previous = r#"[{
            "account":{"harness":"kiro","account":"/u/.kiro","name":"Kiro"},
            "tried":1000,"read":1000,"problem":null,
            "usage":{"plan":"Pro","pools":[],"credits":{"left":80.0,"currency":null,"unlimited":false,"resets":2000}}
        }]"#;
        fs::write(dir.join("readings.json"), previous).unwrap();

        let account = Account {
            harness: "kiro".into(),
            account: "/u/.kiro".into(),
            name: "Kiro".into(),
            key_hash: None,
        };
        let report = Quota::new(&home).read(
            &[account],
            Mode::Cached,
            || 1050,
            |_| Err("not called".into()),
        );
        assert_eq!(report.accounts.len(), 1);
        let reading = &report.accounts[0];
        assert_eq!(reading.problem, None);
        assert_eq!(reading.banked_resets, None);
        let credits = reading.credits.as_ref().unwrap();
        assert_eq!(credits.left, Some(80.0));
        assert_eq!(credits.spent, None);
        assert_eq!(credits.spent_month, None);
        assert_eq!(credits.parts, Vec::new());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn attempts_and_resets_control_freshness() {
        let mut saved = Saved {
            account: Account {
                harness: "codex".into(),
                account: "a".into(),
                name: "A".into(),
                key_hash: None,
            },
            key_hash: None,
            tried: Some(1000),
            read: Some(1000),
            problem: None,
            usage: Usage {
                pools: vec![Pool {
                    name: None,
                    windows: vec![Window {
                        name: "5h".into(),
                        minutes: Some(300),
                        left: 20.0,
                        resets: Some(1010),
                    }],
                }],
                ..Usage::default()
            },
        };
        assert!(!due(&saved, 1059));
        assert!(due(&saved, 1060));
        saved.problem = Some("not signed in".into());
        assert!(!due(&saved, 1599));
        assert!(due(&saved, 1600));
        saved.problem = None;
        saved.read = Some(1020);
        assert!(!due(&saved, 1179));
        assert!(due(&saved, 1180));
        saved.account.harness = "antigravity".into();
        assert!(!due(&saved, 1599));
        assert!(due(&saved, 1600));
        saved.tried = Some(2000);
        assert!(!due(&saved, 1000));
    }
}

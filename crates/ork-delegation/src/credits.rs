//! Watching Codex's session rollout log to stop a run that begins to spend bought credits.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ork_home::at;
use serde_json::Value;

/// How often new rollout lines are checked.
const CHECK_EVERY: Duration = Duration::from_secs(2);

/// Longest a Codex run that needs the log may go without a readable rollout file.
const LOG_GRACE: Duration = Duration::from_secs(120);

/// Longest a Codex run that needs the log may go without seeing a `rate_limits` line.
const LIMITS_GRACE: Duration = Duration::from_secs(600);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CreditStop {
    Spent,
    NoLog,
    NoLimits,
}

pub(crate) struct CreditsWatch {
    sessions: PathBuf,
    file: Option<(PathBuf, u64)>,
    previous_balance: Option<f64>,
    saw_limits: bool,
    next_check: Instant,
    begun: Instant,
    needed_at: Instant,
    last_readable: Option<Instant>,
}

/// Checks before starting a run without a recent quota reading that Codex's session directory
/// (and any existing rollout file for a resumed session) can be read.
pub fn verify_codex_log(codex_home: &Path, existing_session: Option<&str>) -> io::Result<()> {
    check_readable_dir_or_missing(codex_home)?;
    let sessions = codex_home.join("sessions");
    if check_readable_dir_or_missing(&sessions)?
        && let Some(id) = existing_session.filter(|id| !id.is_empty())
    {
        let missing = || {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("{}: no session log for {id}", sessions.display()),
            )
        };
        let rollout = latest_rollout(&sessions, id).ok_or_else(missing)?;
        File::open(&rollout).map_err(|error| at(&rollout, &error))?;
    }
    Ok(())
}

fn check_readable_dir_or_missing(path: &Path) -> io::Result<bool> {
    match fs::read_dir(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let parent = path.ancestors().skip(1).find(|it| it.exists());
            parent.map_or(Ok(false), |p| {
                fs::read_dir(p).map(|_| false).map_err(|e| at(p, &e))
            })
        }
        Err(e) => Err(at(path, &e)),
    }
}

impl CreditsWatch {
    pub(crate) fn new(home: &Path, session: Option<&str>, allowance_for: Option<Duration>) -> Self {
        Self::new_at(home, session, allowance_for, Instant::now())
    }

    fn new_at(
        home: &Path,
        session: Option<&str>,
        allowance_for: Option<Duration>,
        now: Instant,
    ) -> Self {
        let sessions = home.join("sessions");
        let file = session
            .and_then(|id| latest_rollout(&sessions, id))
            .and_then(|path| read_chunk(&path, 0).map(|(_, next)| (path, next)));
        Self {
            sessions,
            file,
            previous_balance: None,
            saw_limits: false,
            next_check: now,
            begun: now,
            needed_at: allowance_for.map_or(now, |left| now + left),
            last_readable: None,
        }
    }

    /// Checks new lines every two seconds, and requires a readable log with limits once needed.
    pub(crate) fn poll(&mut self, session: Option<&str>) -> Option<CreditStop> {
        self.poll_at(session, Instant::now())
    }

    fn poll_at(&mut self, session: Option<&str>, now: Instant) -> Option<CreditStop> {
        if now < self.next_check {
            return None;
        }
        self.next_check = now + CHECK_EVERY;
        if let Some(session) = session.filter(|id| !id.is_empty())
            && self.read_session(session, now) == Some(true)
        {
            return Some(CreditStop::Spent);
        }
        if now < self.needed_at {
            return None;
        }
        let since_read = self.last_readable.unwrap_or(self.begun);
        if now.saturating_duration_since(since_read) >= LOG_GRACE {
            return Some(CreditStop::NoLog);
        }
        (!self.saw_limits && now.saturating_duration_since(self.begun) >= LIMITS_GRACE)
            .then_some(CreditStop::NoLimits)
    }

    /// Checks remaining lines once more without throttling after the worker has ended.
    pub(crate) fn check_final(&mut self, session: Option<&str>) -> bool {
        session
            .filter(|id| !id.is_empty())
            .is_some_and(|id| self.read_session(id, Instant::now()) == Some(true))
    }

    fn read_session(&mut self, session: &str, now: Instant) -> Option<bool> {
        let latest = latest_rollout(&self.sessions, session)?;
        let offset = match &self.file {
            Some((prev, off)) if *prev == latest => *off,
            Some((prev, off)) => {
                if let Some((tail, _)) = read_chunk(prev, *off)
                    && self.scan(&tail)
                {
                    self.file = Some((latest, 0));
                    return Some(true);
                }
                0
            }
            None => 0,
        };
        let (chunk, next) = read_chunk(&latest, offset)?;
        self.file = Some((latest, next));
        self.last_readable = Some(now);
        Some(self.scan(&chunk))
    }

    fn scan(&mut self, chunk: &[u8]) -> bool {
        String::from_utf8_lossy(chunk)
            .lines()
            .any(|l| self.spends_credits(l))
    }

    fn spends_credits(&mut self, line: &str) -> bool {
        let Some(limits) = rate_limits(line) else {
            return false;
        };
        self.saw_limits = true;
        let credits = limits.get("credits");
        let balance = credits.and_then(|it| it.get("balance")).and_then(number);
        if let Some(current) = balance.filter(|value| *value >= 0.0) {
            let shrank = self.previous_balance.is_some_and(|before| current < before);
            self.previous_balance = Some(current);
            if shrank {
                return true;
            }
        }
        window_reached_hundred(&limits) && has_credits(credits, balance)
    }
}

fn rate_limits(line: &str) -> Option<Value> {
    let message: Value = serde_json::from_str(line).ok()?;
    if message.get("type").and_then(Value::as_str) != Some("event_msg") {
        return None;
    }
    let payload = message.get("payload")?;
    if payload.get("type").and_then(Value::as_str) != Some("token_count") {
        return None;
    }
    payload
        .get("rate_limits")
        .or_else(|| message.get("rate_limits"))
        .filter(|it| it.is_object())
        .cloned()
}

fn window_reached_hundred(limits: &Value) -> bool {
    ["primary", "secondary"].into_iter().any(|key| {
        limits
            .get(key)
            .and_then(|window| window.get("used_percent"))
            .and_then(number)
            .is_some_and(|used| used >= 100.0)
    })
}

fn has_credits(credits: Option<&Value>, balance: Option<f64>) -> bool {
    let Some(credits) = credits.filter(|it| it.is_object()) else {
        return false;
    };
    if credits.get("unlimited").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    match (credits.get("has_credits").and_then(Value::as_bool), balance) {
        (Some(false), _) | (None, None) => false,
        (_, Some(amount)) => amount > 0.0,
        (Some(true), None) => true,
    }
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse::<f64>().ok())
        .filter(|it| it.is_finite())
}

fn subdirs(directory: &Path) -> Vec<PathBuf> {
    fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .collect()
}

fn latest_rollout(sessions: &Path, session: &str) -> Option<PathBuf> {
    let suffix = format!("-{session}.jsonl");
    subdirs(sessions)
        .into_iter()
        .flat_map(|year| subdirs(&year))
        .flat_map(|month| subdirs(&month))
        .flat_map(|day| subdirs(&day))
        .filter(|file| {
            file.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("rollout-") && name.ends_with(&suffix))
        })
        .max()
}

fn read_chunk(path: &Path, mut offset: u64) -> Option<(Vec<u8>, u64)> {
    let mut file = File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    if length < offset {
        offset = 0;
    }
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let Some(last) = bytes.iter().rposition(|byte| *byte == b'\n') else {
        return Some((Vec::new(), offset));
    };
    bytes.truncate(last + 1);
    let consumed = u64::try_from(bytes.len()).ok()?;
    Some((bytes, offset.saturating_add(consumed)))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    use super::CreditStop::{NoLimits, NoLog, Spent};
    use super::CreditsWatch;

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn line(primary: f64, has_credits: bool, balance: &str) -> String {
        format!(
            r#"{{"type":"event_msg","payload":{{"type":"token_count","rate_limits":{{"primary":{{"used_percent":{primary}}},"credits":{{"has_credits":{has_credits},"unlimited":false,"balance":"{balance}"}}}}}}}}"#
        )
    }

    #[test]
    fn aging_quota_ten_minute_limit_check_and_per_file_offsets_work() {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let home = std::env::temp_dir().join(format!("ork-credits-{}-{id}", std::process::id()));
        let day = home.join("sessions/2026/12/23");
        fs::create_dir_all(&day).unwrap();
        let (f1, f2, f3) = (
            day.join("rollout-1-s-1.jsonl"),
            day.join("rollout-2-s-1.jsonl"),
            day.join("rollout-1-s-2.jsonl"),
        );
        let (t0, sec) = (Instant::now(), Duration::from_secs);

        // (a) Quota reading valid at start ages out at t0 + 1800s; log becomes required then.
        let mut aging = CreditsWatch::new_at(&home, None, Some(sec(1800)), t0);
        assert_eq!(aging.poll_at(Some("s-1"), t0 + sec(1799)), None);
        assert_eq!(aging.poll_at(Some("s-1"), t0 + sec(1802)), Some(NoLog));

        // (b) Readable log without rate_limits passes 2m but stops at 10m (600s).
        fs::write(&f3, "{\"type\":\"session_meta\"}\n").unwrap();
        let mut nolimits = CreditsWatch::new_at(&home, None, None, t0);
        assert_eq!(nolimits.poll_at(Some("s-2"), t0 + sec(200)), None);
        assert_eq!(nolimits.poll_at(Some("s-2"), t0 + sec(599)), None);
        assert_eq!(nolimits.poll_at(Some("s-2"), t0 + sec(601)), Some(NoLimits));

        // (c) Resumed file skips old lines, while a newer file for the same session starts at 0.
        let history = format!(
            "{}\n{}\n",
            line(20.0, true, "15.0"),
            line(30.0, true, "12.5")
        );
        fs::write(&f1, &history).unwrap();
        let mut resumed = CreditsWatch::new_at(&home, Some("s-1"), None, t0);
        assert_eq!(resumed.poll_at(Some("s-1"), t0), None);
        fs::write(&f2, format!("{}\n", line(100.0, true, "5.0"))).unwrap();
        assert_eq!(resumed.poll_at(Some("s-1"), t0 + sec(3)), Some(Spent));

        fs::remove_file(&f3).unwrap();
        assert_eq!(
            CreditsWatch::new_at(&home, None, None, t0).poll_at(Some("s-2"), t0 + sec(121)),
            Some(NoLog)
        );
        let _ = fs::remove_dir_all(&home);
    }
}

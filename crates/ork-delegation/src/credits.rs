//! Watching Codex's session rollout log to stop a run that begins to spend bought credits.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

/// How often new rollout lines are checked.
const CHECK_EVERY: Duration = Duration::from_secs(2);

pub(crate) struct CreditsWatch {
    sessions: PathBuf,
    path: Option<PathBuf>,
    offset: u64,
    previous_balance: Option<f64>,
    next_check: Instant,
}

impl CreditsWatch {
    pub(crate) fn new(codex_home: &Path, existing_session: Option<&str>) -> Self {
        let sessions = codex_home.join("sessions");
        let path = existing_session.and_then(|id| latest_rollout(&sessions, id));
        let offset = path.as_deref().map_or(0, complete_bytes);
        Self {
            sessions,
            path,
            offset,
            previous_balance: None,
            next_check: Instant::now(),
        }
    }

    /// Checks new lines when two seconds have passed. True once the account spends credits.
    pub(crate) fn poll(&mut self, session: Option<&str>) -> bool {
        let Some(session) = session.filter(|id| !id.is_empty()) else {
            return false;
        };
        if Instant::now() < self.next_check {
            return false;
        }
        self.next_check = Instant::now() + CHECK_EVERY;
        self.check_now(session)
    }

    fn check_now(&mut self, session: &str) -> bool {
        let Some(latest) = latest_rollout(&self.sessions, session) else {
            return false;
        };
        if self.path.as_ref() != Some(&latest) {
            self.path = Some(latest);
            self.offset = 0;
        }
        let Some(path) = self.path.as_deref() else {
            return false;
        };
        let Some((chunk, next_offset)) = read_complete(path, self.offset) else {
            return false;
        };
        self.offset = next_offset;
        let text = String::from_utf8_lossy(&chunk);
        text.lines().any(|line| self.spends_credits(line))
    }

    fn spends_credits(&mut self, line: &str) -> bool {
        let Some(limits) = rate_limits(line) else {
            return false;
        };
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

fn complete_bytes(path: &Path) -> u64 {
    read_complete(path, 0).map_or(0, |(_, next)| next)
}

fn read_complete(path: &Path, mut offset: u64) -> Option<(Vec<u8>, u64)> {
    let mut file = File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    if length < offset {
        offset = 0;
    }
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let last = bytes.iter().rposition(|byte| *byte == b'\n')?;
    bytes.truncate(last + 1);
    let consumed = u64::try_from(bytes.len()).ok()?;
    Some((bytes, offset.saturating_add(consumed)))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    use serde_json::json;

    use super::CreditsWatch;

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn token_line(primary: f64, has_credits: bool, unlimited: bool, balance: &str) -> String {
        json!({
            "type": "event_msg",
            "payload": {
                "type": "token_count",
                "rate_limits": {
                    "primary": { "used_percent": primary, "window_minutes": 10080 },
                    "secondary": null,
                    "credits": {
                        "has_credits": has_credits,
                        "unlimited": unlimited,
                        "balance": balance,
                    }
                }
            }
        })
        .to_string()
    }

    #[test]
    fn full_window_with_credits_or_falling_balance_triggers_while_odd_files_do_not() {
        let home = std::env::temp_dir().join(format!(
            "ork-credits-watch-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let day = home.join("sessions/2026/12/23");
        fs::create_dir_all(&day).unwrap();
        let file = day.join("rollout-150000-s-1.jsonl");

        let mut missing = CreditsWatch::new(&home, None);
        assert!(!missing.check_now("s-1"));

        // Pre-existing lines before a resumed run do not count against the new run.
        let history = format!(
            "{}\n{}\n",
            token_line(20.0, true, false, "15.00"),
            token_line(30.0, true, false, "12.50")
        );
        fs::write(&file, &history).unwrap();
        let mut resumed = CreditsWatch::new(&home, Some("s-1"));
        assert!(!resumed.check_now("s-1"));

        // Broken JSON, partial trailing line, and 100% without credits stop nothing.
        let more = format!(
            "not json\n{}\n{{\"partial\":",
            token_line(100.0, false, false, "0.00")
        );
        fs::write(&file, format!("{history}{more}")).unwrap();
        assert!(!resumed.check_now("s-1"));

        // Balance shrinking across two lines of this run triggers.
        let spend = format!(
            "{history}not json\n{}\n{}\n{}\n",
            token_line(100.0, false, false, "0.00"),
            token_line(40.0, true, false, "12.50"),
            token_line(45.0, true, false, "12.40")
        );
        fs::write(&file, &spend).unwrap();
        assert!(resumed.check_now("s-1"));

        // 100% window while credits exist triggers on a single line.
        let file_two = day.join("rollout-160000-s-2.jsonl");
        fs::write(
            &file_two,
            format!("{}\n", token_line(100.0, true, false, "5.00")),
        )
        .unwrap();
        let mut full = CreditsWatch::new(&home, None);
        assert!(full.check_now("s-2"));

        let _ = fs::remove_dir_all(&home);
    }
}

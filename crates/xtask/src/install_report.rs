//! Reporting, timestamps and backup paths for `cargo xtask install`.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Default)]
pub(crate) struct Log {
    pub(crate) lines: Vec<String>,
    pub(crate) problems: Vec<String>,
}

impl Log {
    pub(crate) fn action(&mut self, verb: &str, detail: &str) {
        self.lines.push(format!("{verb:<8} {detail}"));
    }

    pub(crate) fn problem(&mut self, message: &str) {
        if !self.problems.iter().any(|existing| existing == message) {
            self.problems.push(message.to_owned());
        }
    }
}

#[derive(Debug)]
pub(crate) struct Report {
    pub(crate) ok: bool,
    pub(crate) lines: Vec<String>,
    pub(crate) problems: Vec<String>,
    pub(crate) copies_tilde: Option<String>,
    pub(crate) copies_utc: Option<String>,
    pub(crate) rollback_setup: bool,
    pub(crate) extra_rollback_copies: Vec<String>,
    pub(crate) rollback_removes: Vec<String>,
    pub(crate) left_for_you: Vec<String>,
    pub(crate) incomplete_note: Option<String>,
    pub(crate) is_check: bool,
}

impl Report {
    pub(crate) fn fatal(message: impl Into<String>, is_check: bool) -> Self {
        Self {
            ok: false,
            lines: Vec::new(),
            problems: vec![message.into()],
            copies_tilde: None,
            copies_utc: None,
            rollback_setup: false,
            extra_rollback_copies: Vec::new(),
            rollback_removes: Vec::new(),
            left_for_you: Vec::new(),
            incomplete_note: None,
            is_check,
        }
    }

    pub(crate) fn render(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.is_check && (self.ok || !self.lines.is_empty()) {
            out.push("Nothing was changed (--check).".to_owned());
        }
        out.extend(self.lines.iter().cloned());
        out.extend(self.problems.iter().map(|p| format!("error: {p}")));
        if let Some(copies) = &self.copies_tilde {
            if !out.is_empty() {
                out.push(String::new());
            }
            out.push(format!("Copies of what was changed: {copies}"));
            out.push("To go back, run this here and then log in again:".to_owned());
            if self.rollback_setup {
                out.push("  ork setup --remove".to_owned());
            }
            out.push(format!("  cp -pPR {copies}/home/. ~/"));
            for extra in &self.extra_rollback_copies {
                out.push(format!("  {extra}"));
            }
            for script in &self.rollback_removes {
                out.push(format!("  sh {script} --remove"));
            }
            if let Some(utc) = &self.copies_utc {
                out.push(format!(
                    "It brings the files back as they were at {utc}. What changed in them since is lost."
                ));
            }
        }
        if !self.left_for_you.is_empty() {
            if !out.is_empty() {
                out.push(String::new());
            }
            out.push("Left for you:".to_owned());
            out.extend(self.left_for_you.iter().map(|item| format!("- {item}")));
        }
        if let Some(note) = &self.incomplete_note {
            if !out.is_empty() {
                out.push(String::new());
            }
            out.push(note.clone());
        }
        out
    }
}

pub(crate) fn copies_tilde_path(
    home: &Path,
    copies: &Path,
    is_check: bool,
    copied_any: bool,
) -> Option<String> {
    (!is_check && copied_any).then(|| {
        copies.strip_prefix(home).map_or_else(
            |_| copies.display().to_string(),
            |rel| format!("~/{}", rel.display()),
        )
    })
}

pub(crate) fn unique_copies_dir(home: &Path) -> PathBuf {
    let base = home.join(".local/state/ork-install");
    let stamp = utc_timestamp(now_secs());
    let first = base.join(&stamp);
    if !first.exists() {
        return first;
    }
    (2..1000_u32)
        .map(|suffix| base.join(format!("{stamp}-{suffix}")))
        .find(|candidate| !candidate.exists())
        .unwrap_or(first)
}

pub(crate) fn copies_utc_time(copies: &Path) -> String {
    if let Some(stamp) = copies
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|s| s.get(..20))
        && let Some(parsed) = parse_stamp_to_human(stamp)
    {
        return parsed;
    }
    let (year, month, day, hour, min, sec) = civil_utc(now_secs());
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{min:02}:{sec:02} UTC")
}

pub(crate) fn utc_timestamp(secs: u64) -> String {
    let (year, month, day, hour, min, sec) = civil_utc(secs);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}-{min:02}-{sec:02}Z")
}

pub(crate) fn format_incomplete_note(items: &[&str], desktop: bool) -> String {
    let pending = match items {
        [] => String::new(),
        [only] => (*only).to_owned(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    };
    let retry_cmd = if desktop {
        "cargo xtask install --desktop"
    } else {
        "cargo xtask install"
    };
    format!(
        "Not done yet: {pending}. Fix what failed above and run {retry_cmd} again. That run makes \
         copies of its own: to go back after it, copy those back first and these last."
    )
}

pub(crate) fn shell_word(text: &str) -> String {
    let plain = text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-~+".contains(c));
    if plain && !text.is_empty() {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn civil_utc(secs: u64) -> (u64, u64, u64, u64, u64, u64) {
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let (hour, min, sec) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    year += u64::from(month <= 2);
    (year, month, day, hour, min, sec)
}

fn parse_stamp_to_human(stamp: &str) -> Option<String> {
    let b = stamp.as_bytes();
    let seps = b.get(4) == Some(&b'-')
        && b.get(7) == Some(&b'-')
        && b.get(10) == Some(&b'T')
        && b.get(13) == Some(&b'-')
        && b.get(16) == Some(&b'-')
        && b.get(19) == Some(&b'Z');
    let digits = [0..4, 5..7, 8..10, 11..13, 14..16, 17..19]
        .into_iter()
        .all(|r| {
            stamp
                .get(r)
                .is_some_and(|s| s.bytes().all(|c| c.is_ascii_digit()))
        });
    if !seps || !digits {
        return None;
    }
    Some(format!(
        "{} {}:{}:{} UTC",
        stamp.get(..10)?,
        stamp.get(11..13)?,
        stamp.get(14..16)?,
        stamp.get(17..19)?
    ))
}

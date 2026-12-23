//! ork status: which sessions are open, and who is inside the gate.

use std::fmt;

use ork_gate::{Gate, Inside};
use ork_sessions::{Session, Sessions};
use serde::Serialize;

use crate::commands::{home, running};
use crate::environment::Environment;
use crate::error::Error;
use crate::table::Table;

#[derive(Serialize)]
pub(crate) struct Status {
    sessions: Vec<Session>,
    /// The name of the session that asks.
    you: Option<String>,
    gate: Inside,
    /// When this was so, in seconds since 1970.
    now: u64,
}

pub(crate) fn run(environment: &Environment) -> Result<Status, Error> {
    let home = home(environment)?;
    let now = environment.now;
    let sessions = Sessions::new(home.root());
    Ok(Status {
        sessions: sessions.open(now).map_err(Error::Look)?,
        you: running(&sessions, environment).map(|session| session.name),
        gate: Gate::new(home.root()).inside().map_err(Error::Look)?,
        now,
    })
}

impl fmt::Display for Status {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rows = self.sessions.iter().map(|it| self.row(it));
        let rows: Vec<_> = rows.collect();
        if rows.is_empty() {
            writeln!(formatter, "no open sessions")?;
        } else {
            writeln!(formatter, "{}", Table(rows))?;
        }
        match (self.gate.is_taken, &self.gate.holder) {
            (false, _) => write!(formatter, "gate: free"),
            (true, None) => write!(formatter, "gate: taken"),
            (true, Some(holder)) => write!(formatter, "gate: {holder}"),
        }
    }
}

impl Status {
    fn row(&self, session: &Session) -> [String; 6] {
        let is_you = self.you.as_ref() == Some(&session.name);
        let age = age(self.now.saturating_sub(session.since));
        let account = session.home.as_deref().and_then(|home| home.file_name());
        let account = account.map(|name| format!(" ({})", name.to_string_lossy()));
        [
            session.name.clone() + if is_you { " (you)" } else { "" },
            format!("{} {age}", session.state.name()),
            session.harness.clone() + &account.unwrap_or_default(),
            session.model.clone().unwrap_or_else(|| "-".to_owned()),
            session.worktree.display().to_string(),
            session.focus.clone().unwrap_or_default(),
        ]
    }
}

/// A duration in its largest unit.
fn age(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m", seconds / 60),
        3600..86_400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::age;

    #[test]
    fn an_age_has_one_unit() {
        for (seconds, expected) in [
            (0, "0s"),
            (59, "59s"),
            (60, "1m"),
            (3599, "59m"),
            (3600, "1h"),
            (86_399, "23h"),
            (86_400, "1d"),
            (604_799, "6d"),
        ] {
            assert_eq!(age(seconds), expected);
        }
    }
}

//! ork status: which sessions are open, and who is inside the gate.

use std::fmt;

use ork_gate::{Gate, Inside};
use ork_sessions::{Session, Sessions, State};
use serde::Serialize;

use crate::commands::home;
use crate::environment::Environment;
use crate::error::Error;
use crate::table::Table;

#[derive(Serialize)]
pub(crate) struct Status {
    sessions: Vec<Session>,
    gate: Inside,
    /// When this was so, in seconds since 1970.
    now: u64,
}

pub(crate) fn run(environment: &Environment) -> Result<Status, Error> {
    let home = home(environment)?;
    let now = environment.now;
    Ok(Status {
        sessions: Sessions::new(home.root()).open(now).map_err(Error::Look)?,
        gate: Gate::new(home.root()).inside().map_err(Error::Look)?,
        now,
    })
}

impl fmt::Display for Status {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rows: Vec<_> = self.sessions.iter().map(|it| row(it, self.now)).collect();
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

fn row(session: &Session, now: u64) -> [String; 5] {
    let state = match session.state {
        State::Working => "working",
        State::Idle => "idle",
    };
    let account = session.home.as_deref().and_then(|home| home.file_name());
    let account = account.map(|name| format!(" ({})", name.to_string_lossy()));
    [
        session.name.clone(),
        format!("{state} {}", age(now.saturating_sub(session.since))),
        session.harness.clone() + &account.unwrap_or_default(),
        session.model.clone().unwrap_or_else(|| "-".to_owned()),
        session.worktree.display().to_string(),
    ]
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

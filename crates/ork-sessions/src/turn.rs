//! The end of a turn that its harness does not report.

use std::io;

use crate::{Session, Sessions, State};

impl Sessions {
    /// Notes that the turn of a session has failed, if it is still the turn that the session is seen in
    /// here. No hook runs then, so whoever finds out does that. The next hook knows better.
    pub fn note_failed_turn(&self, seen: &Session, now: u64) -> io::Result<bool> {
        self.change(&seen.harness, &seen.id, now, |session| {
            if session.state == State::Working && session.since == seen.since {
                session.state = State::Idle;
                session.since = now;
                session.asking.remove(&seen.id);
            }
        })
    }
}

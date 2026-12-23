//! ork focus: say what this session is doing.

use std::fmt;

use ork_sessions::{Session, Sessions};
use serde::Serialize;

use crate::commands::{home, own};
use crate::environment::Environment;
use crate::error::Error;

#[derive(Serialize)]
pub(crate) struct Report {
    name: String,
    focus: String,
}

pub(crate) fn run(words: &[String], environment: &Environment) -> Result<Report, Error> {
    let sessions = Sessions::new(home(environment)?.root());
    set(&sessions, own(&sessions, environment)?, &words.join(" "))
}

pub(crate) fn set(sessions: &Sessions, own: Session, text: &str) -> Result<Report, Error> {
    let focus = sessions.set_focus(&own, text);
    Ok(Report {
        focus: focus.map_err(Error::Focus)?,
        name: own.name,
    })
}

impl fmt::Display for Report {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.focus.is_empty() {
            return write!(formatter, "{} says nothing now", self.name);
        }
        write!(formatter, "{}: {}", self.name, self.focus)
    }
}

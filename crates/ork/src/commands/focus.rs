//! ork focus: say what this session is doing.

use std::fmt;

use ork_sessions::Sessions;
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
    let session = own(&sessions, environment)?;
    let focus = sessions.set_focus(&session, &words.join(" "));
    Ok(Report {
        name: session.name,
        focus: focus.map_err(Error::Focus)?,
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

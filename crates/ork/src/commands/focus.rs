//! ork focus: say what this session is doing.

use std::fmt;

use ork_home::Home;
use ork_sessions::{Session, Sessions};
use serde::Serialize;

use crate::commands::{home, own};
use crate::environment::Environment;
use crate::error::Error;
use crate::herdr;

#[derive(Serialize)]
pub(crate) struct Report {
    name: String,
    focus: String,
}

pub(crate) fn run(words: &[String], environment: &Environment) -> Result<Report, Error> {
    let home = home(environment)?;
    let sessions = Sessions::new(home.root());
    set(
        &home,
        &sessions,
        own(&sessions, environment)?,
        &words.join(" "),
        environment,
    )
}

pub(crate) fn set(
    home: &Home,
    sessions: &Sessions,
    mut own: Session,
    text: &str,
    environment: &Environment,
) -> Result<Report, Error> {
    let focus = sessions.set_focus(&own, text).map_err(Error::Focus)?;
    own.focus = (!focus.is_empty()).then(|| focus.clone());
    herdr::renew_label(home, sessions, &own, environment);
    Ok(Report {
        focus,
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

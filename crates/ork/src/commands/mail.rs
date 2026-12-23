//! ork mail: send messages to other sessions, and read what they sent.

mod delivery;
mod ended;

use std::time::{Duration, Instant};
use std::{fmt, thread};

use ork_harness::Harness;
use ork_home::Home;
use ork_mail::{Letter, Mail, Message, ORK, USER};
use ork_sessions::{Session, Sessions};
use serde::Serialize;

use self::delivery::{Postman, tell};
pub(crate) use self::delivery::{catch_up, start_again};
pub(crate) use self::ended::{notify_ended, reconcile, reconcile_and_clear};
use crate::cli::MailAction;
use crate::commands::{self, home, own};
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::texts::{self, Access};

/// Stands for every other session of the project.
const PROJECT: &str = "project";

/// How often someone who waits looks into a mailbox.
const PAUSE: Duration = Duration::from_millis(100);

/// What a session does with its mail.
pub(crate) struct Desk<'a> {
    home: &'a Home,
    sessions: Sessions,
    mail: Mail,
    /// The session itself, and how its agent calls ork.
    own: Session,
    access: Access<'a>,
    environment: &'a Environment,
}

#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum Report {
    Sent {
        sent: Vec<Receipt>,
    },
    /// The messages that a session had not read.
    Unread {
        messages: Vec<Message>,
        #[serde(skip)]
        text: String,
    },
    Acknowledged {
        read: Vec<String>,
    },
}

/// What became of a message.
#[derive(Serialize)]
pub(crate) struct Receipt {
    to: String,
    harness: String,
    id: String,
    #[serde(skip)]
    mailbox: String,
    #[serde(flatten)]
    outcome: Outcome,
}

#[derive(Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase", tag = "outcome", content = "reason")]
enum Outcome {
    /// The agent works, and reads it on the way.
    Working,
    /// The agent has asked its user something, and reads it when it goes on.
    Asking,
    /// The session was idle. It was woken, and has read it.
    Woken,
    /// The session was idle, and was told about it, but has not read it so far.
    Told,
    /// The session was idle, and this program could not wake it. This is why. A hook tries again.
    Later(String),
    /// It is read with the next prompt, or before when something else makes the agent work. This is why.
    Waiting(String),
    /// The session has ended; the message stays in its mailbox in case it is resumed.
    Ended,
}

pub(crate) fn run(action: &MailAction, environment: &Environment) -> Result<Report, Error> {
    let home = home(environment)?;
    let sessions = Sessions::new(home.root());
    let access = Access::Command(&environment.program);
    match action {
        MailAction::Send { quiet, to, text } => {
            let (to, words) = send_arguments(to.as_deref(), text)?;
            let text = commands::text(words)?;
            if !environment.is_worker && environment.session_variables().is_empty() {
                return send_from_user(&home, to, &text, *quiet, environment);
            }
            let own = own(&sessions, environment)?;
            Desk::new(&home, own, access, environment).send(to, &text, *quiet)
        }
        MailAction::Ack { ids } => {
            let own = own(&sessions, environment)?;
            Desk::new(&home, own, access, environment).acknowledge(ids)
        }
        MailAction::Read => {
            let own = own(&sessions, environment)?;
            Desk::new(&home, own, access, environment).wait(|_| false)
        }
        MailAction::Wait { seconds } => {
            let own = own(&sessions, environment)?;
            Desk::new(&home, own, access, environment).wait(|waited| waited.as_secs() < *seconds)
        }
    }
}

fn send_arguments<'a>(
    to: Option<&'a str>,
    words: &'a [String],
) -> Result<(&'a str, &'a [String]), Error> {
    if let Some(to) = to {
        return Ok((to, words));
    }
    match words {
        [to, rest @ ..] if !rest.is_empty() => Ok((to.as_str(), rest)),
        _ => Err(Error::NoText),
    }
}

fn send_from_user(
    home: &Home,
    to: &str,
    text: &str,
    is_quiet: bool,
    environment: &Environment,
) -> Result<Report, Error> {
    if to.eq_ignore_ascii_case(PROJECT) {
        return Err(Error::NoSession);
    }
    reconcile(home, None, environment);
    let sessions = Sessions::new(home.root());
    let open = sessions
        .open(environment::now().as_secs())
        .map_err(Error::Look)?;
    let Some(recipient) = target(to, &open).cloned() else {
        return Err(no_recipient(to, &open));
    };
    let letter = Letter {
        from: USER,
        harness: None,
        text,
        is_quiet,
        to_project: false,
    };
    Postman {
        home,
        sessions: &sessions,
        mail: &Mail::new(home.root()),
        environment,
    }
    .deliver(vec![recipient], letter)
}

impl<'a> Desk<'a> {
    pub(crate) fn new(
        home: &'a Home,
        own: Session,
        access: Access<'a>,
        environment: &'a Environment,
    ) -> Self {
        Self {
            home,
            sessions: Sessions::new(home.root()),
            mail: Mail::new(home.root()),
            own,
            access,
            environment,
        }
    }

    pub(crate) fn send(&self, to: &str, text: &str, is_quiet: bool) -> Result<Report, Error> {
        reconcile(self.home, None, self.environment);
        let to_project = to.eq_ignore_ascii_case(PROJECT);
        let recipients = self.recipients(to)?;
        let letter = Letter {
            from: &self.own.name,
            harness: Some(&self.own.harness),
            text,
            is_quiet,
            to_project,
        };
        Postman {
            home: self.home,
            sessions: &self.sessions,
            mail: &self.mail,
            environment: self.environment,
        }
        .deliver(recipients, letter)
    }

    /// Waits until there is a message, as long as it should after the time that it has waited.
    pub(crate) fn wait(&self, goes_on: impl Fn(Duration) -> bool) -> Result<Report, Error> {
        let start = Instant::now();
        let mailbox = self.own.key();
        // There a hook follows before the agent can mark a message, and would show it once more.
        let is_read = self.own.harness == Harness::Antigravity.name();
        let look = || {
            reconcile(self.home, Some(&mailbox), self.environment);
            let messages = if is_read {
                self.mail.take(&mailbox, 0, |_| true)
            } else {
                self.mail.unread(&mailbox)
            };
            messages.map_err(Error::Mailbox)
        };
        let mut messages = look()?;
        while messages.is_empty() && goes_on(start.elapsed()) {
            thread::sleep(PAUSE);
            // Meanwhile the one who waits may have gone, and would not see what is taken now.
            if goes_on(start.elapsed()) {
                messages = look()?;
            }
        }
        let text = match messages.as_slice() {
            [] => "no mail".to_owned(),
            _ if is_read => texts::delivery(&messages, self.access),
            _ => texts::unread(&messages, self.access),
        };
        Ok(Report::Unread { messages, text })
    }

    pub(crate) fn acknowledge(&self, ids: &[String]) -> Result<Report, Error> {
        if ids.is_empty() {
            return Err(Error::NoMessage(String::new()));
        }
        for id in ids {
            let is_there = self.mail.acknowledge(&self.own.key(), id);
            if !is_there.map_err(Error::Mailbox)? {
                return Err(Error::NoMessage(id.clone()));
            }
        }
        Ok(Report::Acknowledged { read: ids.to_vec() })
    }

    fn recipients(&self, to: &str) -> Result<Vec<Session>, Error> {
        let mut others = self
            .sessions
            .open(environment::now().as_secs())
            .map_err(Error::Look)?;
        others.retain(|other| other.key() != self.own.key());
        let found: Vec<_> = if to.eq_ignore_ascii_case(PROJECT) {
            others
                .iter()
                .filter(|other| other.project == self.own.project)
                .cloned()
                .collect()
        } else {
            target(to, &others).cloned().into_iter().collect()
        };
        if found.is_empty() {
            return Err(no_recipient(to, &others));
        }
        Ok(found)
    }
}

/// The session with this name or harness id. Agents shorten names, so the first word of a name will do
/// if it fits no other session.
fn target<'a>(to: &str, sessions: &'a [Session]) -> Option<&'a Session> {
    let lower = to.to_lowercase();
    if matches!(lower.as_str(), PROJECT | USER | ORK) {
        return None;
    }
    let mut by_id = sessions.iter().filter(|it| it.id == to);
    let exact_id = by_id.next().filter(|_| by_id.next().is_none());
    let start = format!("{lower}-");
    let mut short = sessions.iter().filter(|it| it.name.starts_with(&start));
    let only = short.next().filter(|_| short.next().is_none());
    sessions
        .iter()
        .find(|it| it.name == lower)
        .or(exact_id)
        .or(only)
}

fn no_recipient(to: &str, others: &[Session]) -> Error {
    let describe = |other: &Session| format!("{} ({})", other.name, other.harness);
    Error::NoRecipient {
        to: to.to_owned(),
        others: others.iter().map(describe).collect(),
    }
}

impl fmt::Display for Report {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sent { sent } => {
                let lines: Vec<_> = sent.iter().map(ToString::to_string).collect();
                formatter.write_str(&lines.join("\n"))
            }
            Self::Unread { text, .. } => formatter.write_str(text),
            Self::Acknowledged { read } => write!(formatter, "read: {}", read.join(" ")),
        }
    }
}

impl fmt::Display for Receipt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} ", self.to)?;
        match &self.outcome {
            Outcome::Working => formatter.write_str(
                "is working, and reads this on the way or when its turn ends. If the turn is broken \
                 off, it reads this with its next prompt",
            ),
            Outcome::Asking => {
                formatter.write_str("waits for its user, and reads this when it goes on")
            }
            Outcome::Woken => formatter.write_str("was idle, and is reading this now"),
            Outcome::Told => {
                formatter.write_str("was idle and has been told, but has not read this yet")
            }
            Outcome::Later(reason) => write!(
                formatter,
                "was idle, and this command could not wake it: {reason}. Hooks try again for a \
                 minute. If that fails too, it reads this with its next prompt"
            ),
            Outcome::Waiting(reason) => {
                write!(
                    formatter,
                    "reads this with its next prompt at the latest: {reason}"
                )
            }
            Outcome::Ended => {
                formatter.write_str("has ended; the message waits in case the session is resumed")
            }
        }
    }
}

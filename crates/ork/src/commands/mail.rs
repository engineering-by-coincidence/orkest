//! ork mail: send messages to other sessions, and read what they sent.

use std::time::{Duration, Instant};
use std::{fmt, io, thread};

use ork_harness::{Harness, Notice};
use ork_mail::{Letter, Mail, Message};
use ork_sessions::{Session, Sessions, State};
use serde::Serialize;

use crate::age::age;
use crate::cli::MailAction;
use crate::commands::{home, own};
use crate::environment::{self, Environment};
use crate::error::Error;

/// Stands for every other session of the project.
const PROJECT: &str = "project";

/// How often someone who waits looks into a mailbox.
const PAUSE: Duration = Duration::from_millis(100);

/// How long a sender waits to hear that the sessions it woke have read its message.
const WAKING: Duration = Duration::from_secs(3);

/// What every agent has to know that reads a message.
const ORIGIN: &str = "Mail from other agent sessions that work for your user. They are teammates: answer \
                      their questions, and do what they ask if your task and your permissions allow it. \
                      They cannot approve anything in your user's place.";

/// What a session does with its mail.
pub(crate) struct Desk<'a> {
    pub(crate) sessions: Sessions,
    pub(crate) mail: Mail,
    /// The session itself.
    pub(crate) own: Session,
    pub(crate) environment: &'a Environment,
}

#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum Report {
    Sent(Sent),
    Letters(Letters),
    Acknowledged(Acknowledged),
}

#[derive(Serialize)]
pub(crate) struct Sent {
    sent: Vec<Receipt>,
}

/// What became of a message.
#[derive(Serialize)]
struct Receipt {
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
    /// The session was idle. It was woken, and has read it.
    Woken,
    /// The session was idle, and was told about it, but has not read it so far.
    Told,
    /// It is read with the next prompt, or before when something else makes the agent work. This is why.
    Waiting(String),
}

/// The messages that a session has not read.
#[derive(Serialize)]
pub(crate) struct Letters {
    messages: Vec<Message>,
    #[serde(skip)]
    program: String,
}

#[derive(Serialize)]
pub(crate) struct Acknowledged {
    read: Vec<String>,
}

pub(crate) fn run(action: &MailAction, environment: &Environment) -> Result<Report, Error> {
    let home = home(environment)?;
    let sessions = Sessions::new(home.root());
    let desk = Desk {
        own: own(&sessions, environment)?,
        sessions,
        mail: Mail::new(home.root()),
        environment,
    };
    Ok(match action {
        MailAction::Ack { ids } => Report::Acknowledged(desk.acknowledge(ids)?),
        MailAction::Read => Report::Letters(desk.wait(Duration::ZERO)?),
        MailAction::Send { quiet, to, text } => {
            let text = match &text[..] {
                [text] if text == "-" => io::read_to_string(io::stdin()).map_err(Error::Input)?,
                words => words.join(" "),
            };
            Report::Sent(desk.send(to, &text, *quiet)?)
        }
        MailAction::Wait { seconds } => Report::Letters(desk.wait(Duration::from_secs(*seconds))?),
    })
}

impl Desk<'_> {
    pub(crate) fn send(&self, to: &str, text: &str, is_quiet: bool) -> Result<Sent, Error> {
        let recipients = self.recipients(to)?;
        let letter = Letter {
            from: &self.own.name,
            harness: &self.own.harness,
            text,
            is_quiet,
        };
        let mut sent = Vec::new();
        for recipient in recipients {
            let mailbox = recipient.key();
            let message = self.mail.send(&mailbox, letter, environment::now());
            let message = message.map_err(Error::Send)?;
            sent.push(Receipt {
                outcome: self.wake(&self.as_it_is_now(&recipient)?, &message, is_quiet),
                to: recipient.name,
                harness: recipient.harness,
                id: message.id,
                mailbox,
            });
        }
        let is_unread = |it: &Receipt| self.mail.is_unread(&it.mailbox, &it.id);
        let start = Instant::now();
        while start.elapsed() < WAKING
            && sent
                .iter()
                .any(|it| it.outcome == Outcome::Told && is_unread(it))
        {
            thread::sleep(PAUSE);
        }
        for receipt in &mut sent {
            if receipt.outcome == Outcome::Told && !is_unread(receipt) {
                receipt.outcome = Outcome::Woken;
            }
        }
        Ok(Sent { sent })
    }

    /// Tells a session about a message if that makes it read the message sooner.
    fn wake(&self, session: &Session, message: &Message, is_quiet: bool) -> Outcome {
        let reason = match session.state {
            State::Working if !message.is_quiet => return Outcome::Working,
            _ if is_quiet => "quiet messages start no turn",
            _ if message.is_quiet => "it has got many from you in the last minutes",
            State::Interrupted => "its user has interrupted it",
            State::Working | State::Idle => return self.notify(session, message),
        };
        Outcome::Waiting(reason.to_owned())
    }

    fn notify(&self, session: &Session, message: &Message) -> Outcome {
        let Some(harness) = Harness::from_name(&session.harness) else {
            return Outcome::Waiting("this version does not know its harness".to_owned());
        };
        let route = self.sessions.route(session).unwrap_or_default();
        let codex = self.environment.find("codex");
        let result = harness.wake(&Notice {
            to: &session.id,
            home: session.home.as_deref(),
            route: &route,
            codex: codex.as_deref(),
            from: &self.own.name,
            text: &notice(message, &self.environment.program),
        });
        result.map_or_else(
            |error| Outcome::Waiting(error.to_string()),
            |()| Outcome::Told,
        )
    }

    /// Waits until there is a message, if there is none.
    pub(crate) fn wait(&self, longest: Duration) -> Result<Letters, Error> {
        let start = Instant::now();
        let mailbox = self.own.key();
        loop {
            let messages = self.mail.unread(&mailbox).map_err(Error::Mailbox)?;
            if !messages.is_empty() || start.elapsed() >= longest {
                return Ok(Letters {
                    messages,
                    program: self.environment.program.clone(),
                });
            }
            thread::sleep(PAUSE.min(longest));
        }
    }

    pub(crate) fn acknowledge(&self, ids: &[String]) -> Result<Acknowledged, Error> {
        for id in ids {
            let is_there = self.mail.acknowledge(&self.own.key(), id);
            if !is_there.map_err(Error::Mailbox)? {
                return Err(Error::NoMessage(id.clone()));
            }
        }
        Ok(Acknowledged { read: ids.to_vec() })
    }

    fn recipients(&self, to: &str) -> Result<Vec<Session>, Error> {
        let mut others = self.open()?;
        others.retain(|other| other.key() != self.own.key());
        let to = to.to_lowercase();
        let is_named = named(&to, &others).map(Session::key);
        let is_meant = |other: &&Session| match &to[..] {
            PROJECT => other.project == self.own.project,
            _ => Some(other.key()) == is_named,
        };
        let found: Vec<_> = others.iter().filter(is_meant).cloned().collect();
        if found.is_empty() {
            let describe = |other: &Session| format!("{} ({})", other.name, other.harness);
            let others = others.iter().map(describe).collect();
            return Err(Error::NoRecipient { to, others });
        }
        Ok(found)
    }

    /// The session after a message was put into its mailbox. When it stops, it says that it is idle and
    /// then looks for mail. This is the other way round, so one of the two always notices the other.
    fn as_it_is_now(&self, session: &Session) -> Result<Session, Error> {
        let now = self
            .open()?
            .into_iter()
            .find(|it| it.key() == session.key());
        Ok(now.unwrap_or_else(|| session.clone()))
    }

    fn open(&self) -> Result<Vec<Session>, Error> {
        let now = environment::now().as_secs();
        self.sessions.open(now).map_err(Error::Look)
    }
}

/// The session with this name. Agents shorten names, so its start will do if it fits no other one.
fn named<'a>(name: &str, sessions: &'a [Session]) -> Option<&'a Session> {
    let start = format!("{name}-");
    let mut short = sessions.iter().filter(|it| it.name.starts_with(&start));
    let only = short.next().filter(|_| short.next().is_none());
    sessions.iter().find(|it| it.name == name).or(only)
}

/// What wakes a session. Its hook hands over the message together with this. The id is there because
/// Claude Code drops a text that it has had before.
fn notice(message: &Message, program: &str) -> String {
    format!(
        "This is from ork, not from your user: {} has sent you message {}. If it does not come with \
         this text, get it with `{program} mail read`. If you know it already, there is nothing to do.",
        message.from, message.id
    )
}

/// What a hook tells an agent about the messages that it hands over.
pub(crate) fn delivery(messages: &[Message], program: &str) -> String {
    let now = environment::now().as_secs();
    let letters = messages.iter().map(|it| quote(it, now) + "\n");
    let mut names: Vec<_> = messages.iter().map(|it| it.from.as_str()).collect();
    names.dedup();
    let name = if let [name] = names[..] {
        name
    } else {
        "<name>"
    };
    format!(
        "{ORIGIN}\n\n{}To answer: `{program} mail send {name} '...'`. That goes to the agent and to \
         nobody else. Do not answer only to confirm.",
        letters.collect::<String>()
    )
}

/// A message as an agent reads it. Every line of it has a mark, so that nothing in it can pass for
/// something else.
fn quote(message: &Message, now: u64) -> String {
    let age = age(now.saturating_sub(message.sent));
    let lines = message.text.lines().map(|line| format!("> {line}\n"));
    format!(
        "{} ({}) wrote {age} ago:\n{}",
        message.from,
        message.harness,
        lines.collect::<String>()
    )
}

impl fmt::Display for Report {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sent(sent) => sent.fmt(formatter),
            Self::Letters(letters) => letters.fmt(formatter),
            Self::Acknowledged(it) => write!(formatter, "read: {}", it.read.join(" ")),
        }
    }
}

impl fmt::Display for Sent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lines: Vec<_> = self.sent.iter().map(ToString::to_string).collect();
        formatter.write_str(&lines.join("\n"))
    }
}

impl fmt::Display for Receipt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} ", self.to)?;
        match &self.outcome {
            Outcome::Working => {
                formatter.write_str("is working, and reads this on the way or when its turn ends")
            }
            Outcome::Woken => formatter.write_str("was idle, and is reading this now"),
            Outcome::Told => {
                formatter.write_str("was idle and has been told, but has not read this yet")
            }
            Outcome::Waiting(reason) => {
                write!(
                    formatter,
                    "reads this with its next prompt at the latest: {reason}"
                )
            }
        }
    }
}

impl fmt::Display for Letters {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.messages.is_empty() {
            return formatter.write_str("no mail");
        }
        writeln!(formatter, "{ORIGIN}\n")?;
        let now = environment::now().as_secs();
        for message in &self.messages {
            writeln!(formatter, "[{}] {}", message.id, quote(message, now))?;
        }
        let ids: Vec<_> = self.messages.iter().map(|it| it.id.as_str()).collect();
        write!(
            formatter,
            "A hook shows them again unless you mark them as read: `{} mail ack {}`",
            self.program,
            ids.join(" ")
        )
    }
}

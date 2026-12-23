//! ork mail: send messages to other sessions, and read what they sent.

use std::time::{Duration, Instant};
use std::{fmt, thread};

use ork_harness::{Harness, Notice, WakeError};
use ork_home::Home;
use ork_mail::{Letter, Mail, Message};
use ork_sessions::{Session, Sessions, State};
use serde::Serialize;

use crate::cli::MailAction;
use crate::commands::{self, home, own};
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::texts::{self, Access};

/// Stands for every other session of the project.
const PROJECT: &str = "project";

/// How often someone who waits looks into a mailbox.
const PAUSE: Duration = Duration::from_millis(100);

/// How long a sender waits to hear that the sessions it woke have read its message.
const WAKING: Duration = Duration::from_secs(3);

/// How long a hook wakes others before it lets its own agent go on.
const FAVOUR: Duration = Duration::from_millis(500);

/// How many seconds after a message hooks still try to wake its recipient. The machine may be busy, but
/// each try can hold up another agent.
const TRIED: u64 = 60;

/// What a session does with its mail.
pub(crate) struct Desk<'a> {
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
}

pub(crate) fn run(action: &MailAction, environment: &Environment) -> Result<Report, Error> {
    let home = home(environment)?;
    let sessions = Sessions::new(home.root());
    let own = own(&sessions, environment)?;
    let access = Access::Command(&environment.program);
    let desk = Desk::new(&home, own, access, environment);
    match action {
        MailAction::Ack { ids } => desk.acknowledge(ids),
        MailAction::Read => desk.wait(|_| false),
        MailAction::Send { quiet, to, text } => desk.send(to, &commands::text(text)?, *quiet),
        MailAction::Wait { seconds } => desk.wait(|waited| waited.as_secs() < *seconds),
    }
}

impl<'a> Desk<'a> {
    pub(crate) fn new(
        home: &Home,
        own: Session,
        access: Access<'a>,
        environment: &'a Environment,
    ) -> Self {
        Self {
            sessions: Sessions::new(home.root()),
            mail: Mail::new(home.root()),
            own,
            access,
            environment,
        }
    }

    pub(crate) fn send(&self, to: &str, text: &str, is_quiet: bool) -> Result<Report, Error> {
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
        Ok(Report::Sent { sent })
    }

    /// Tells a session about a message if that makes it read the message sooner.
    fn wake(&self, session: &Session, message: &Message, is_quiet: bool) -> Outcome {
        let reason = match session.state {
            _ if is_quiet => "quiet messages start no turn",
            _ if message.is_quiet => "it has got many from you in the last minutes",
            State::Working | State::Idle if session.is_asking() => return Outcome::Asking,
            State::Working => return Outcome::Working,
            State::Interrupted => "its user has interrupted it",
            State::Idle => return self.notify(session, message),
        };
        Outcome::Waiting(reason.to_owned())
    }

    fn notify(&self, session: &Session, message: &Message) -> Outcome {
        let Err(error) = tell(session, message, &self.sessions, self.environment) else {
            return Outcome::Told;
        };
        let reason = error.to_string();
        if error.is_final() || self.mail.leave(&session.key(), &message.id).is_err() {
            return Outcome::Waiting(reason);
        }
        Outcome::Later(reason)
    }

    /// Waits until there is a message, as long as it should after the time that it has waited.
    pub(crate) fn wait(&self, goes_on: impl Fn(Duration) -> bool) -> Result<Report, Error> {
        let start = Instant::now();
        let mailbox = self.own.key();
        // There a hook follows before the agent can mark a message, and would show it once more.
        let is_read = self.own.harness == Harness::Antigravity.name();
        let look = || {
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
        let text = match messages[..] {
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

/// Wakes the sessions that other programs could not wake. This is for a hook, which runs outside of the
/// sandbox of its agent, and reads the mail of its own session anyway.
pub(crate) fn catch_up(home: &Home, own: &str, environment: &Environment) {
    let start = Instant::now();
    let (sessions, mail) = (Sessions::new(home.root()), Mail::new(home.root()));
    for (mailbox, message) in mail.take_over() {
        let now = environment::now().as_secs();
        let mut open = sessions.open(now).unwrap_or_default().into_iter();
        let is_meant = |it: &Session| it.key() == mailbox && it.key() != own;
        let is_free = |it: &Session| it.state == State::Idle && !it.is_asking();
        let recipient = open.find(|it| is_meant(it) && is_free(it));
        let told = recipient.map(|it| tell(&it, &message, &sessions, environment));
        // The next hook goes on with what is left, and with this one if it may work then.
        if let Some(Err(error)) = told {
            if !error.is_final() && now.saturating_sub(message.sent) < TRIED {
                let _ = mail.leave(&mailbox, &message.id);
            }
            break;
        }
        if start.elapsed() > FAVOUR {
            break;
        }
    }
}

/// Starts a new turn for a session's own mail, when a hook cannot keep its agent going any more.
pub(crate) fn start_again(
    home: &Home,
    own: &Session,
    environment: &Environment,
) -> Result<(), Error> {
    let (mail, mailbox) = (Mail::new(home.root()), own.key());
    let unread = mail.unread(&mailbox).map_err(Error::Mailbox)?;
    let Some(message) = unread.iter().find(|it| !it.is_quiet) else {
        return Ok(());
    };
    if tell(own, message, &Sessions::new(home.root()), environment).is_err() {
        // The hook of another session tries again.
        mail.leave(&mailbox, &message.id).map_err(Error::Mailbox)?;
    }
    Ok(())
}

/// Tells an idle session about a message, which makes it read that.
fn tell(
    session: &Session,
    message: &Message,
    sessions: &Sessions,
    environment: &Environment,
) -> Result<(), WakeError> {
    let harness = Harness::from_name(&session.harness).ok_or(WakeError::NoHarness)?;
    harness.wake(&Notice {
        to: &session.id,
        home: session.home.as_deref(),
        route: &sessions.route(session).unwrap_or_default(),
        codex: environment.find("codex").as_deref(),
        from: &message.from,
        text: &texts::notice(message, Access::of(harness, &environment.program)),
    })
}

/// The session with this name. Agents shorten names, so its start will do if it fits no other one.
fn named<'a>(name: &str, sessions: &'a [Session]) -> Option<&'a Session> {
    let start = format!("{name}-");
    let mut short = sessions.iter().filter(|it| it.name.starts_with(&start));
    let only = short.next().filter(|_| short.next().is_none());
    sessions.iter().find(|it| it.name == name).or(only)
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
        }
    }
}

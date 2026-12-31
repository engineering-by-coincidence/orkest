//! ork mail: send messages to other sessions, and read what they sent.

mod delivery;
mod ended;

use std::time::{Duration, Instant};
use std::{fmt, thread};

use ork_harness::Harness;
use ork_home::Home;
use ork_mail::{Answer, Letter, Mail, Message, ORK, Taken, USER};
use ork_sessions::{Session, Sessions};
use serde::{Deserialize, Serialize};

pub(crate) use self::delivery::{FAVOUR, catch_up, pass_on, start_again, take_letters};
use self::delivery::{Postman, tell};
pub(crate) use self::ended::{
    end_session, finish_handovers, notify_ended, notify_ended_with, reconcile,
};
use crate::cli::MailAction;
use crate::commands::remote::Origin;
use crate::commands::{self, home, own};
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::texts::{self, Access};

/// Stands for every other session of the project.
pub(crate) const PROJECT: &str = "project";

/// How often someone who waits looks into a mailbox.
const PAUSE: Duration = Duration::from_millis(100);

/// The same for a background job, which waits for days.
const LONG_PAUSE: Duration = Duration::from_millis(500);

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
        #[serde(skip)]
        taken: Option<Taken>,
    },
    Acknowledged {
        read: Vec<String>,
    },
}

impl Report {
    pub(crate) fn into_taken(self) -> Option<Taken> {
        match self {
            Self::Unread { taken, .. } => taken,
            _ => None,
        }
    }

    /// True once everyone has read what was sent.
    pub(crate) fn is_read(&self, mail: &Mail) -> bool {
        let Self::Sent { sent } = self else {
            return true;
        };
        !sent.iter().any(|it| mail.is_unread(&it.mailbox, &it.id))
    }
}

/// What became of a message.
#[derive(Deserialize, Serialize)]
pub(crate) struct Receipt {
    pub(crate) to: String,
    harness: String,
    id: String,
    #[serde(skip, default)]
    mailbox: String,
    #[serde(flatten)]
    outcome: Outcome,
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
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

pub(crate) fn run(
    action: &MailAction,
    origin: Origin<'_>,
    environment: &Environment,
) -> Result<Report, Error> {
    let home = home(environment)?;
    let sessions = Sessions::new(home.root());
    let access = Access::Command(&environment.program);
    match action {
        MailAction::Send { quiet, to, text } => {
            let (to, words) = send_arguments(to.as_deref(), text)?;
            let text = commands::text(words)?;
            let is_from_here = !environment.session_variables().is_empty();
            if origin.asked_as.is_some() || (!environment.is_worker && !is_from_here) {
                let from = origin.asked_by.unwrap_or(USER);
                return send_from_outside(&home, from, to, &text, *quiet, environment);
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
            Desk::new(&home, own, access, environment).wait(|| true, |_| false)
        }
        MailAction::Wait { seconds } => {
            let own = own(&sessions, environment)?;
            let desk = Desk::new(&home, own, access, environment);
            if desk.own.harness == Harness::Kiro.name() {
                return desk.wait_kiro(*seconds);
            }
            desk.wait(|| true, |waited| waited.as_secs() < *seconds)
        }
    }
}

pub(crate) fn send_arguments<'a>(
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

/// Sends what the user says, or a session of another machine.
fn send_from_outside(
    home: &Home,
    from: &str,
    to: &str,
    text: &str,
    is_quiet: bool,
    environment: &Environment,
) -> Result<Report, Error> {
    if to.eq_ignore_ascii_case(PROJECT) {
        return Err(Error::NoSession);
    }
    reconcile(home, None, None, environment);
    let sessions = Sessions::new(home.root());
    let open = sessions
        .open(environment::now().as_secs())
        .map_err(Error::Look)?;
    let Some(recipient) = target(to, &open)?.cloned() else {
        return Err(no_recipient(to, &open));
    };
    let letter = Letter {
        from,
        harness: None,
        text,
        is_quiet,
        to_project: false,
    };
    pass_on(home, letter, recipient, Answer::Perhaps, environment)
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
        reconcile(self.home, None, None, self.environment);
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
            answer: Answer::Perhaps,
            environment: self.environment,
        }
        .deliver(recipients, letter)
    }

    /// Waits until there is a message, as long as it is wanted and within the time limit.
    pub(crate) fn wait(
        &self,
        is_wanted: impl Fn() -> bool,
        goes_on: impl Fn(Duration) -> bool,
    ) -> Result<Report, Error> {
        let (start, mailbox) = (Instant::now(), self.own.key());
        // There a hook follows before the agent can mark a message, and would show it once more.
        let is_read = self.own.harness == Harness::Antigravity.name();
        let (messages, taken) = loop {
            if !is_wanted() {
                return Ok(empty_unread());
            }
            reconcile(self.home, Some(&mailbox), None, self.environment);
            let found = if is_read {
                let taken = self
                    .mail
                    .take(&mailbox, 0, |_| true)
                    .map_err(Error::Mailbox)?;
                (taken.to_vec(), Some(taken))
            } else {
                (self.mail.unread(&mailbox).map_err(Error::Mailbox)?, None)
            };
            if !found.0.is_empty() || !goes_on(start.elapsed()) {
                break found;
            }
            thread::sleep(PAUSE);
            // Meanwhile the one who waits may have gone, and would not see what is taken now.
        };
        if !is_wanted() {
            return Ok(empty_unread());
        }
        let text = match messages.as_slice() {
            [] => "no mail".to_owned(),
            _ if is_read => texts::delivery(&messages, self.access),
            _ => texts::unread(&messages, self.access),
        };
        Ok(Report::Unread {
            messages,
            text,
            taken,
        })
    }

    /// Waits in a background job of a Kiro session until that is idle and has mail, which its hook
    /// then hands over. A session at work gets it after its next tool, and an interrupted one waits
    /// for its user.
    fn wait_kiro(&self, seconds: u64) -> Result<Report, Error> {
        let mailbox = self.own.key();
        let say = |text| Report::Unread {
            messages: Vec::new(),
            text,
            taken: None,
        };
        let Some(_lock) = self.mail.try_wait(&mailbox).map_err(Error::Mailbox)? else {
            return Ok(say(texts::wait_running(&self.environment.program)));
        };
        let start = Instant::now();
        loop {
            reconcile(self.home, Some(&mailbox), None, self.environment);
            let now = environment::now().as_secs();
            let Some(current) = self.sessions.get(&self.own.harness, &self.own.id, now) else {
                return Ok(empty_unread());
            };
            if current.state == ork_sessions::State::Idle
                && !current.is_asking()
                && self
                    .mail
                    .unread(&mailbox)
                    .map_err(Error::Mailbox)?
                    .iter()
                    .any(|message| !message.is_quiet)
            {
                return Ok(say(texts::MAIL_NEXT_PROMPT.to_owned()));
            }
            if start.elapsed().as_secs() >= seconds {
                return Ok(empty_unread());
            }
            thread::sleep(LONG_PAUSE);
        }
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
            target(to, &others)?.cloned().into_iter().collect()
        };
        if found.is_empty() {
            return Err(no_recipient(to, &others));
        }
        Ok(found)
    }
}

/// The session with this name or harness id. Agents shorten names, so the first word of a name will do
/// if it fits no other session. A full name shared by several open sessions is refused with their ids.
fn target<'a>(to: &str, sessions: &'a [Session]) -> Result<Option<&'a Session>, Error> {
    let lower = to.to_lowercase();
    if matches!(lower.as_str(), PROJECT | USER | ORK) {
        return Ok(None);
    }
    let by_name: Vec<_> = sessions.iter().filter(|it| it.name == lower).collect();
    if let [only] = by_name.as_slice() {
        return Ok(Some(*only));
    } else if by_name.len() > 1 {
        let ids = by_name
            .iter()
            .map(|it| format!("{} ({})", it.id, it.harness))
            .collect();
        return Err(Error::AmbiguousRecipient {
            to: to.to_owned(),
            ids,
        });
    }
    let mut by_id = sessions.iter().filter(|it| it.id == to);
    let exact_id = by_id.next().filter(|_| by_id.next().is_none());
    let start = format!("{lower}-");
    let mut short = sessions.iter().filter(|it| it.name.starts_with(&start));
    Ok(exact_id.or_else(|| short.next().filter(|_| short.next().is_none())))
}

fn empty_unread() -> Report {
    Report::Unread {
        messages: Vec::new(),
        text: "no mail".to_owned(),
        taken: None,
    }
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

//! Putting messages into mailboxes, following `/clear` handovers, and waking idle recipients.

use std::thread;
use std::time::{Duration, Instant};

use ork_harness::{Harness, Notice, WakeError};
use ork_home::Home;
use ork_mail::{Letter, Mail, Message};
use ork_sessions::{Session, Sessions, State};

use super::ended::reconcile_ids;
use super::{Outcome, PAUSE, Receipt, Report, notify_ended, reconcile};
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::texts::{self, Access};

/// How long a sender waits to hear that the sessions it woke have read its message.
const WAKING: Duration = Duration::from_secs(3);

/// How long a hook wakes others before it lets its own agent go on.
const FAVOUR: Duration = Duration::from_millis(500);

/// How many seconds after a message hooks still try to wake its recipient. The machine may be busy, but
/// each try can hold up another agent.
const TRIED: u64 = 60;

/// How many chained `/clear` handovers to follow when a recipient changes id during delivery.
const HANDOVER_STEPS: usize = 8;

pub(super) struct Postman<'a> {
    pub(super) home: &'a Home,
    pub(super) sessions: &'a Sessions,
    pub(super) mail: &'a Mail,
    pub(super) environment: &'a Environment,
}

impl Postman<'_> {
    pub(super) fn deliver(
        &self,
        recipients: Vec<Session>,
        letter: Letter<'_>,
    ) -> Result<Report, Error> {
        let mut sent = Vec::new();
        for recipient in recipients {
            let mailbox = recipient.key();
            let mut message = self
                .mail
                .send(&mailbox, letter, environment::now())
                .map_err(Error::Send)?;
            let (current, mailbox, has_ended) =
                self.follow_handover(recipient, mailbox, &mut message)?;
            let outcome = if has_ended {
                let now = environment::now().as_secs();
                notify_ended(self.home, &current, Some(now), None, self.environment);
                reconcile(self.home, None, self.environment);
                Outcome::Ended
            } else {
                self.wake(&current, &mailbox, &message, letter.is_quiet)
            };
            sent.push(Receipt {
                to: current.name,
                harness: current.harness,
                id: message.id,
                mailbox,
                outcome,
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

    /// Follows a recipient across `/clear` if its name has moved to a new session while the
    /// message was written, updating `message.id` whenever a collision renumbers it.
    fn follow_handover(
        &self,
        mut recipient: Session,
        mut mailbox: String,
        message: &mut Message,
    ) -> Result<(Session, String, bool), Error> {
        for _ in 0..HANDOVER_STEPS {
            let open = self
                .sessions
                .open(environment::now().as_secs())
                .map_err(Error::Look)?;
            if let Some(same) = open.iter().find(|it| it.key() == mailbox) {
                return Ok((same.clone(), mailbox, false));
            }
            let Some(next) = open.iter().find(|it| it.name == recipient.name) else {
                return Ok((recipient, mailbox, true));
            };
            let renumbered = self
                .mail
                .hand_over(&mailbox, &next.key())
                .map_err(Error::Mailbox)?;
            if let Some(new_id) = renumbered.get(&message.id) {
                message.id.clone_from(new_id);
            }
            mailbox = next.key();
            recipient = next.clone();
        }
        Ok((recipient, mailbox, false))
    }

    /// Tells a session about a message if that makes it read the message sooner.
    fn wake(&self, session: &Session, mailbox: &str, message: &Message, is_quiet: bool) -> Outcome {
        if !self.mail.is_unread(mailbox, &message.id) {
            return Outcome::Woken;
        }
        let reason = match session.state {
            _ if is_quiet => "quiet messages start no turn",
            _ if message.is_quiet => "it has got many from you in the last minutes",
            State::Working | State::Idle if session.is_asking() => return Outcome::Asking,
            State::Working => return Outcome::Working,
            State::Interrupted => "its user has interrupted it",
            State::Idle => return self.notify(session, mailbox, message),
        };
        Outcome::Waiting(reason.to_owned())
    }

    fn notify(&self, session: &Session, mailbox: &str, message: &Message) -> Outcome {
        let Err(error) = tell(session, message, self.sessions, self.environment) else {
            return Outcome::Told;
        };
        let reason = error.to_string();
        if error.is_final() || self.mail.leave(mailbox, &message.id).is_err() {
            return Outcome::Waiting(reason);
        }
        Outcome::Later(reason)
    }
}

/// Wakes the sessions that other programs could not wake, returning any gone session ids claimed
/// for Herdr label removal. This is for a hook, which runs outside of the sandbox of its agent, and
/// reads the mail of its own session anyway.
pub(crate) fn catch_up(home: &Home, own: &str, environment: &Environment) -> Vec<String> {
    let gone_ids = reconcile_ids(home, Some(own), environment);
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
    gone_ids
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
pub(super) fn tell(
    session: &Session,
    message: &Message,
    sessions: &Sessions,
    environment: &Environment,
) -> Result<(), WakeError> {
    let harness = Harness::from_name(&session.harness).ok_or(WakeError::NoHarness)?;
    let program = match harness {
        Harness::ClaudeCode => None,
        Harness::Codex | Harness::Antigravity => environment.find(harness.worker().program()),
    };
    harness.wake(&Notice {
        to: &session.id,
        home: session.home.as_deref(),
        route: &sessions.route(session).unwrap_or_default(),
        program: program.as_deref(),
        from: &message.from,
        text: &texts::notice(message, Access::of(harness, &environment.program)),
    })
}

//! Putting messages into mailboxes, following `/clear` handovers, and waking idle recipients.

use std::thread;
use std::time::{Duration, Instant};

use ork_harness::{Harness, Notice, WakeError};
use ork_home::Home;
use ork_mail::{Letter, Mail, Message, Taken};
use ork_sessions::{Session, Sessions, State};

use super::ended::reconcile_ids;
use super::{Outcome, PAUSE, Receipt, Report, notify_ended, reconcile};
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::texts::{self, Access};

/// How long a sender waits to hear that the sessions it woke have read its message.
const WAKING: Duration = Duration::from_secs(3);

/// Shared time budget for everything a hook does besides its own answer.
pub(crate) const FAVOUR: Duration = Duration::from_millis(500);

/// How many seconds after a message hooks still try to wake its recipient. The machine may be busy, but
/// each try can hold up another agent.
const TRIED: u64 = 60;

/// How many chained `/clear` handovers to follow when a recipient changes id during delivery.
const HANDOVER_STEPS: usize = 8;

pub(super) struct Postman<'a> {
    pub(super) home: &'a Home,
    pub(super) sessions: &'a Sessions,
    pub(super) mail: &'a Mail,
    /// True for one who waits until the recipient is done with it.
    pub(super) is_awaited: bool,
    pub(super) environment: &'a Environment,
}

impl Postman<'_> {
    pub(super) fn deliver(
        &self,
        mut recipients: Vec<Session>,
        letter: Letter<'_>,
    ) -> Result<Report, Error> {
        // A window can predate the opt-out. Resolve names first so an ambiguous name stays so.
        if self.environment.opencode_disabled() {
            recipients.retain(|session| session.harness != Harness::OpenCode.name());
            if recipients.is_empty() {
                return Err(Error::OpenCodeDisabled);
            }
        }
        let mut sent = Vec::new();
        for recipient in recipients {
            let mailbox = recipient.key();
            let now = environment::now();
            let stored = if self.is_awaited {
                self.mail.send_and_wait(&mailbox, letter, now)
            } else {
                self.mail.send(&mailbox, letter, now)
            };
            let mut message = stored.map_err(Error::Send)?;
            let (current, mailbox, has_ended) =
                self.follow_handover(recipient, mailbox, &mut message)?;
            let outcome = if has_ended {
                let now = environment::now().as_secs();
                let _ = notify_ended(self.home, &current, Some(now), None, None, self.environment);
                reconcile(self.home, None, None, self.environment);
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

    /// Follows a recipient across recorded `/clear` handovers if it was replaced while the
    /// message was written, updating `message.id` whenever a collision renumbers it.
    fn follow_handover(
        &self,
        mut recipient: Session,
        mut mailbox: String,
        message: &mut Message,
    ) -> Result<(Session, String, bool), Error> {
        for _ in 0..HANDOVER_STEPS {
            let now = environment::now().as_secs();
            let open = self.sessions.open(now).map_err(Error::Look)?;
            if let Some(same) = open.iter().find(|it| it.key() == mailbox) {
                return Ok((same.clone(), mailbox, false));
            }
            let Some(next) = self.sessions.successor(&mailbox, now) else {
                return Ok((recipient, mailbox, true));
            };
            let next_key = next.key();
            let renumbered = self
                .mail
                .hand_over(&mailbox, &next_key, None)
                .map_err(Error::Mailbox)?;
            let _ = self.sessions.finish_handover(&mailbox);
            if let Some(new_id) = renumbered.get(&message.id) {
                message.id.clone_from(new_id);
            }
            mailbox = next_key;
            recipient = next;
        }
        Ok((recipient, mailbox, false))
    }

    /// Tells a session about a message if that makes it read the message sooner.
    fn wake(&self, session: &Session, mailbox: &str, message: &Message, is_quiet: bool) -> Outcome {
        if !self.mail.is_unread(mailbox, &message.id) {
            return Outcome::Woken;
        }
        let reason = match session.state {
            _ if quiet(self.home) => "quiet time is active",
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
        let Err(error) = tell(
            session, message, self.sessions, self.mail, None, self.environment,
        ) else {
            return Outcome::Told;
        };
        let reason = error.to_string();
        if error.is_final() || self.mail.leave(mailbox, &message.id).is_err() {
            return Outcome::Waiting(reason);
        }
        Outcome::Later(reason)
    }
}

/// Sends something for someone who has no mailbox here, or who does not do it themselves.
pub(crate) fn pass_on(
    home: &Home,
    letter: Letter<'_>,
    recipient: Session,
    is_awaited: bool,
    environment: &Environment,
) -> Result<Report, Error> {
    Postman {
        home,
        sessions: &Sessions::new(home.root()),
        mail: &Mail::new(home.root()),
        is_awaited,
        environment,
    }
    .deliver(vec![recipient], letter)
}

/// The mail that a session reads now, from a hook that says this many bytes besides.
pub(crate) fn take_letters(
    home: &Home,
    mailbox: &str,
    access: Access<'_>,
    besides: usize,
    is_wanted: impl Fn(&Message) -> bool,
) -> Result<(Option<String>, Option<Taken>), Error> {
    if quiet(home) {
        return Ok((None, None));
    }
    let taken = Mail::new(home.root())
        .take(mailbox, besides, is_wanted)
        .map_err(Error::Mailbox)?;
    Ok((!taken.is_empty())
        .then(|| (texts::delivery(&taken, access), taken))
        .unzip())
}

/// Wakes the sessions that other programs could not wake, returning any gone session ids claimed
/// for Herdr label removal. This is for a hook, which runs outside of the sandbox of its agent, and
/// reads the mail of its own session anyway.
pub(crate) fn catch_up(
    home: &Home,
    own: &str,
    deadline: Instant,
    environment: &Environment,
) -> Vec<String> {
    let gone_ids = reconcile_ids(home, Some(own), Some(deadline), environment);
    if quiet(home) {
        return gone_ids;
    }
    let (sessions, mail) = (Sessions::new(home.root()), Mail::new(home.root()));
    let mut pending = mail.take_over();
    let mut open = None;
    while Instant::now() < deadline {
        let Some((mailbox, message)) = pending.next() else {
            break;
        };
        let now = environment::now().as_secs();
        let list = open.get_or_insert_with(|| sessions.open(now).unwrap_or_default());
        let is_meant = |it: &&Session| it.key() == mailbox && it.key() != own;
        let is_free = |it: &&Session| it.state == State::Idle && !it.is_asking();
        let recipient = list.iter().find(|it| is_meant(it) && is_free(it));
        let told =
            recipient.map(|it| tell(it, &message, &sessions, &mail, Some(deadline), environment));
        // The next hook goes on with what is left, and with this one if it may work then.
        if let Some(Err(error)) = told {
            if !error.is_final() && now.saturating_sub(message.sent) < TRIED {
                let _ = mail.leave(&mailbox, &message.id);
            }
            break;
        }
    }
    gone_ids
}

/// Starts a new turn for a session's own mail, when a hook cannot keep its agent going any more.
pub(crate) fn start_again(
    home: &Home,
    own: &Session,
    deadline: Instant,
    environment: &Environment,
) -> Result<(), Error> {
    if quiet(home) {
        return Ok(());
    }
    let (mail, mailbox) = (Mail::new(home.root()), own.key());
    let unread = mail.unread(&mailbox).map_err(Error::Mailbox)?;
    let Some(msg) = unread.iter().find(|it| !it.is_quiet) else {
        return Ok(());
    };
    let sessions = Sessions::new(home.root());
    if let Err(error) = tell(own, msg, &sessions, &mail, Some(deadline), environment)
        && !error.is_final()
    {
        // The hook of another session tries again.
        mail.leave(&mailbox, &msg.id).map_err(Error::Mailbox)?;
    }
    Ok(())
}

pub(super) fn quiet(home: &Home) -> bool {
    ork_gate::Gate::new(home.root())
        .quiet()
        .is_ok_and(|q| q.is_some())
}

/// Tells an idle session about a message, which makes it read that.
pub(super) fn tell(
    session: &Session,
    message: &Message,
    sessions: &Sessions,
    mail: &Mail,
    deadline: Option<Instant>,
    environment: &Environment,
) -> Result<(), WakeError> {
    let harness = Harness::from_name(&session.harness).ok_or(WakeError::NoHarness)?;
    if harness == Harness::OpenCode && environment.opencode_disabled() {
        return Err(WakeError::NoHarness);
    }
    let program = match harness {
        Harness::ClaudeCode | Harness::OpenCode | Harness::Kiro => None,
        Harness::Codex | Harness::Antigravity => environment.find(harness.worker().program()),
    };
    let is_waiting = harness == Harness::Kiro && mail.is_waiting(&session.key());
    harness.wake(
        &Notice {
            to: &session.id,
            home: session.home.as_deref(),
            route: &sessions.route(session).unwrap_or_default(),
            program: program.as_deref(),
            is_waiting,
            ork: &environment.program,
            from: &message.from,
            text: &texts::notice(message, Access::of(harness, &environment.program)),
        },
        deadline,
    )
}

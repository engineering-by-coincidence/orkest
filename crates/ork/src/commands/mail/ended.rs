//! Telling senders when a recipient has ended without having read their direct mail.

use std::time::Instant;

use ork_home::Home;
use ork_mail::{Letter, Mail, ORK};
use ork_sessions::{Session, Sessions, State};

use super::tell;
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::{herdr, texts};

/// Retires an explicitly ended session once its unread-mail notices and Herdr cleanup fit.
pub(crate) fn end_session(
    home: &Home,
    sessions: &Sessions,
    (name, id): (&str, &str),
    now: u64,
    deadline: Instant,
    environment: &Environment,
) -> Result<(), Error> {
    let in_herdr = !environment.is_worker && environment.herdr.is_some();
    let marked = sessions
        .mark_ended(name, id, now, in_herdr)
        .map_err(Error::Record)?;
    let mut ids = reconcile_ids(home, None, Some(deadline), environment);
    if marked.is_none()
        && sessions
            .successor(&ork_sessions::key(name, id), now)
            .is_none()
        && !ids.iter().any(|it| it == id)
    {
        ids.push(id.to_owned());
    }
    herdr::clear_owned(environment, &ids, Some(deadline));
    Ok(())
}

/// Finishes any pending `/clear` mailbox handovers before removing old session files.
pub(crate) fn finish_handovers(home: &Home, deadline: Option<Instant>) {
    let now = environment::now().as_secs();
    let (sessions, mail) = (Sessions::new(home.root()), Mail::new(home.root()));
    for (old_key, new_key) in sessions.pending_handovers(now) {
        if deadline.is_some_and(|it| Instant::now() >= it) {
            break;
        }
        if mail.hand_over(&old_key, &new_key, deadline).is_ok() {
            let _ = sessions.finish_handover(&old_key);
        }
    }
}

/// Checks every session on file that is no longer open, notifies open senders of unread mail, and
/// removes its Herdr labels at most once.
pub(crate) fn reconcile(
    home: &Home,
    own: Option<&str>,
    deadline: Option<Instant>,
    environment: &Environment,
) {
    let ids = reconcile_ids(home, own, deadline, environment);
    herdr::clear_owned(environment, &ids, deadline);
}

pub(super) fn reconcile_ids(
    home: &Home,
    own: Option<&str>,
    deadline: Option<Instant>,
    environment: &Environment,
) -> Vec<String> {
    finish_handovers(home, deadline);
    let now = environment::now().as_secs();
    let sessions = Sessions::new(home.root());
    let gone = sessions.gone(now);
    if gone.is_empty() {
        return Vec::new();
    }
    let Ok(open) = sessions.open(now) else {
        return Vec::new();
    };
    let in_herdr = !environment.is_worker && environment.herdr.is_some();
    let fits = || deadline.is_none_or(|it| Instant::now() < it);
    let mut ids = Vec::new();
    for (ended, ended_at, needs_herdr) in &gone {
        if !fits() {
            break;
        }
        let stored = notify_ended_with(
            home,
            &sessions,
            &open,
            (ended, *ended_at),
            (own, deadline),
            environment,
        );
        let labels_ready = if !needs_herdr {
            true
        } else if in_herdr && fits() {
            if !open.iter().any(|it| it.id == ended.id)
                && !ids.contains(&ended.id)
                && sessions.claim_unlabel(&ended.harness, &ended.id)
            {
                ids.push(ended.id.clone());
            }
            true
        } else {
            false
        };
        if stored
            && labels_ready
            && let Some(at) = *ended_at
        {
            let _ = sessions.finish_ended(&ended.harness, &ended.id, at, now);
        }
    }
    ids
}

/// Notifies every open sender whose direct mail to `ended` was not read. Returns `true` when all
/// eligible senders' notices have been stored on disk.
pub(crate) fn notify_ended(
    home: &Home,
    ended: &Session,
    ended_at: Option<u64>,
    own: Option<&str>,
    deadline: Option<Instant>,
    environment: &Environment,
) -> bool {
    let sessions = Sessions::new(home.root());
    let Ok(open) = sessions.open(environment::now().as_secs()) else {
        return false;
    };
    notify_ended_with(
        home,
        &sessions,
        &open,
        (ended, ended_at),
        (own, deadline),
        environment,
    )
}

pub(crate) fn notify_ended_with(
    home: &Home,
    sessions: &Sessions,
    open: &[Session],
    (ended, ended_at): (&Session, Option<u64>),
    (own, deadline): (Option<&str>, Option<Instant>),
    environment: &Environment,
) -> bool {
    let now_secs = environment::now().as_secs();
    if open.iter().any(|it| it.key() == ended.key())
        || sessions.successor(&ended.key(), now_secs).is_some()
    {
        return true;
    }
    let unique_sender = |name: &str| {
        let mut found = open.iter().filter(|it| it.name == name);
        found.next().filter(|_| found.next().is_none())
    };
    let mail = Mail::new(home.root());
    let mut stored = Vec::new();
    let reported = mail.report_unreported(
        &ended.key(),
        deadline,
        |from| unique_sender(from).is_some(),
        |sender_name, messages| {
            let Some(sender) = unique_sender(sender_name) else {
                return false;
            };
            let text = texts::ended_unread(ended, ended_at, now_secs, messages);
            let letter = Letter {
                from: ORK,
                harness: None,
                text: &text,
                is_quiet: false,
                to_project: false,
            };
            mail.send(&sender.key(), letter, environment::now())
                .map(|notice| stored.push((sender.clone(), notice)))
                .is_ok()
        },
    );
    for (sender, notice) in &stored {
        if own != Some(sender.key().as_str())
            && !notice.is_quiet
            && sender.state == State::Idle
            && !sender.is_asking()
            && !super::delivery::quiet(home)
            && let Err(error) = tell(sender, notice, sessions, &mail, deadline, environment)
            && !error.is_final()
        {
            let _ = mail.leave(&sender.key(), &notice.id);
        }
    }
    matches!(reported, Ok(true))
}

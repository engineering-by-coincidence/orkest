//! Telling senders when a recipient has ended without having read their direct mail.

use ork_home::Home;
use ork_mail::{Letter, Mail, Message, ORK};
use ork_sessions::{Session, Sessions, State};

use super::tell;
use crate::environment::{self, Environment};
use crate::{herdr, texts};

/// Checks every session on file that is no longer open, notifies open senders of unread mail, and
/// removes its Herdr labels at most once.
pub(crate) fn reconcile(home: &Home, own: Option<&str>, environment: &Environment) {
    let ids = reconcile_ids(home, own, environment);
    herdr::clear_owned(environment, &ids);
}

/// Reconciles gone sessions on file, and removes Herdr labels for `ended_id` together with any
/// newly discovered gone sessions in one interaction.
pub(crate) fn reconcile_and_clear(
    home: &Home,
    own: Option<&str>,
    ended_id: &str,
    environment: &Environment,
) {
    let mut ids = vec![ended_id.to_owned()];
    for gone_id in reconcile_ids(home, own, environment) {
        if !ids.contains(&gone_id) {
            ids.push(gone_id);
        }
    }
    herdr::clear_owned(environment, &ids);
}

pub(super) fn reconcile_ids(
    home: &Home,
    own: Option<&str>,
    environment: &Environment,
) -> Vec<String> {
    let now = environment::now().as_secs();
    let sessions = Sessions::new(home.root());
    let gone = sessions.gone(now);
    if gone.is_empty() {
        return Vec::new();
    }
    for ended in &gone {
        notify_ended(home, ended, None, own, environment);
    }
    claim_gone_labels(&sessions, &gone, now, environment)
}

fn claim_gone_labels(
    sessions: &Sessions,
    gone: &[Session],
    now: u64,
    environment: &Environment,
) -> Vec<String> {
    if environment.is_worker || environment.herdr.is_none() {
        return Vec::new();
    }
    let open = sessions.open(now).unwrap_or_default();
    let mut ids = Vec::new();
    for ended in gone {
        if !open.iter().any(|it| it.id == ended.id)
            && !ids.contains(&ended.id)
            && sessions.claim_unlabel(&ended.harness, &ended.id)
        {
            ids.push(ended.id.clone());
        }
    }
    ids
}

/// Notifies every open sender whose direct mail to `ended` was not read.
pub(crate) fn notify_ended(
    home: &Home,
    ended: &Session,
    ended_at: Option<u64>,
    own: Option<&str>,
    environment: &Environment,
) {
    let now_secs = environment::now().as_secs();
    let sessions = Sessions::new(home.root());
    let Ok(open) = sessions.open(now_secs) else {
        return;
    };
    if open
        .iter()
        .any(|it| it.key() == ended.key() || it.name == ended.name)
    {
        return;
    }
    let mail = Mail::new(home.root());
    let Ok(claimed) =
        mail.claim_unreported(&ended.key(), |from| open.iter().any(|it| it.name == from))
    else {
        return;
    };
    for (sender_name, messages) in group_by_sender(claimed) {
        let Some(sender) = open.iter().find(|it| it.name == sender_name) else {
            continue;
        };
        let text = texts::ended_unread(ended, ended_at, now_secs, &messages);
        let letter = Letter {
            from: ORK,
            harness: None,
            text: &text,
            is_quiet: false,
            to_project: false,
        };
        let Ok(notice) = mail.send(&sender.key(), letter, environment::now()) else {
            continue;
        };
        wake_sender(&sessions, &mail, sender, &notice, own, environment);
    }
}

fn group_by_sender(claimed: Vec<Message>) -> Vec<(String, Vec<Message>)> {
    let mut groups: Vec<(String, Vec<Message>)> = Vec::new();
    for message in claimed {
        if let Some((_, list)) = groups.iter_mut().find(|(from, _)| *from == message.from) {
            list.push(message);
        } else {
            groups.push((message.from.clone(), vec![message]));
        }
    }
    groups
}

fn wake_sender(
    sessions: &Sessions,
    mail: &Mail,
    sender: &Session,
    notice: &Message,
    own: Option<&str>,
    environment: &Environment,
) {
    if own == Some(sender.key().as_str()) || notice.is_quiet {
        return;
    }
    if sender.state != State::Idle || sender.is_asking() {
        return;
    }
    if let Err(error) = tell(sender, notice, sessions, environment)
        && !error.is_final()
    {
        let _ = mail.leave(&sender.key(), &notice.id);
    }
}

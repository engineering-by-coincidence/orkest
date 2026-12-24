//! Reporting unread direct messages of an ended session at most once, committing only once stored.

use std::io;
use std::path::Path;
use std::time::Instant;

use crate::handover::lock_directory;
use crate::{Mail, Message, ORK, REPORTED, USER, claim_file, file, write_in};

impl Mail {
    /// Calls `deliver(sender, messages)` under the mailbox's report lock for each open sender with
    /// unreported direct unread mail, and marks a sender's messages as reported for good only when
    /// `deliver` returns `true`. Returns `true` when every eligible sender's report is stored.
    pub fn report_unreported(
        &self,
        mailbox: &str,
        deadline: Option<Instant>,
        is_open_sender: impl Fn(&str) -> bool,
        mut deliver: impl FnMut(&str, &[Message]) -> bool,
    ) -> io::Result<bool> {
        let reported = self.directory.join(mailbox).join(REPORTED);
        let eligible = |message: &Message| {
            !message.to_project
                && !matches!(message.from.as_str(), USER | ORK)
                && is_open_sender(&message.from)
        };
        let unrecorded = |message: &Message| !reported.join(file(&message.id)).exists();
        if !self
            .unread(mailbox)?
            .iter()
            .any(|it| eligible(it) && unrecorded(it))
        {
            return Ok(true);
        }
        report_locked(self, mailbox, &reported, deadline, &eligible, &mut deliver)
    }
}

fn report_locked(
    mail: &Mail,
    mailbox: &str,
    reported: &Path,
    deadline: Option<Instant>,
    eligible: &impl Fn(&Message) -> bool,
    deliver: &mut impl FnMut(&str, &[Message]) -> bool,
) -> io::Result<bool> {
    // Lock the mailbox itself: it holds the unread messages, so pruning inside `deliver` cannot
    // remove it while a notice is being stored.
    let mailbox_dir = mail.directory.join(mailbox);
    let Some(_guard) = lock_directory(&mailbox_dir, deadline)? else {
        return Ok(true);
    };
    let pending: Vec<Message> = mail
        .unread(mailbox)?
        .into_iter()
        .filter(|it| eligible(it) && !reported.join(file(&it.id)).exists())
        .collect();
    let mut all_stored = true;
    for (sender, messages) in group_by_sender(pending) {
        if deliver(&sender, &messages) {
            mark_reported(reported, &messages)?;
        } else {
            all_stored = false;
        }
    }
    Ok(all_stored)
}

fn mark_reported(reported: &Path, messages: &[Message]) -> io::Result<()> {
    write_in(reported, || {
        for message in messages {
            let _ = claim_file(&reported.join(file(&message.id)))?;
        }
        Ok(())
    })
}

fn group_by_sender(messages: Vec<Message>) -> Vec<(String, Vec<Message>)> {
    let mut groups: Vec<(String, Vec<Message>)> = Vec::new();
    for message in messages {
        if let Some((_, list)) = groups.iter_mut().find(|(from, _)| *from == message.from) {
            list.push(message);
        } else {
            groups.push((message.from.clone(), vec![message]));
        }
    }
    groups
}

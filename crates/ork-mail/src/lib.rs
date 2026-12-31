//! Messages from one agent session to another.
//!
//! Each session has a mailbox, a directory, and each message is a file in it. To read a message is to
//! move its file, and of two programs that try only one can. So nobody waits for a lock, and no
//! message is shown twice. A message counts as read if the harness kills the hook after it has marked
//! it and before it has answered.

mod error;
mod handover;
mod report;
#[cfg(test)]
mod tests;
mod wait;

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub use crate::error::MailError;
pub use crate::wait::WaitLock;

/// The sender of a message from outside of any session. No session can have this name.
pub const USER: &str = "user";

/// The sender of a notice from ork itself. No session can have this name.
pub const ORK: &str = "ork";

/// How long a message is kept, whether it was read or not.
const KEPT: Duration = Duration::from_hours(7 * 24);

/// The most bytes in one message, with the marks that its lines get. A harness shows an agent only the
/// start of what a hook says when that is longer than about 10,000 bytes.
pub const LONGEST: usize = 6_000;

/// The most bytes that one hook hands over, with some room for the words around them.
const FITS: usize = 9_000;

/// About how many bytes say from whom a message is.
const HEAD: usize = 100;

/// Two agents could answer each other for ever. When one has sent the other this many messages within
/// this time, the ones that follow start no turn.
const BURST: usize = 8;
const BURST_TIME: Duration = Duration::from_mins(10);

/// How often to try again when another program clears an empty directory away at the same moment.
const ATTEMPTS: usize = 64;

/// The messages that were read, inside a mailbox.
const READ: &str = "read";

/// Inside a mailbox: the unread direct messages whose sender was already told that the recipient
/// ended.
pub(crate) const REPORTED: &str = "reported";

/// Inside a mailbox: renumbered message ids from an earlier session handed over at `/clear`.
pub(crate) const MOVED: &str = "moved";

/// Beside the mailboxes: the messages of which their recipients do not know yet. Each is an empty file
/// that is called after the mailbox and the message.
pub(crate) const UNTOLD: &str = "untold";

/// The mailboxes of one ork home.
pub struct Mail {
    directory: PathBuf,
}

/// What a session, the user, or ork sends.
#[derive(Clone, Copy)]
pub struct Letter<'a> {
    /// The name of the session that sends it, or [USER] or [ORK].
    pub from: &'a str,
    /// The harness of that session, when a session sends it.
    pub harness: Option<&'a str>,
    pub text: &'a str,
    pub is_quiet: bool,
    /// True when it goes to every other session of a project rather than one recipient alone.
    pub to_project: bool,
}

/// What comes back for a letter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Answer {
    /// Mail, if its reader has something to say. Two agents could go on like that for ever, so a sender
    /// that writes very often does not wake anyone.
    Perhaps,
    /// A report by mail, for which the sender waits.
    Awaited,
    /// Nothing by mail, because the sender hears it in another way.
    Elsewhere,
}

/// A message in a mailbox.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Message {
    pub id: String,
    pub from: String,
    pub harness: Option<String>,
    pub text: String,
    /// When it was sent, in seconds since 1970.
    pub sent: u64,
    /// True when it starts no turn and keeps none going.
    pub is_quiet: bool,
    /// True when it was sent to a whole project rather than one session alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub to_project: bool,
    /// True when its reader should send no mail for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_no_answer: bool,
}

/// Messages marked as read that return to unread if dropped before [`Taken::commit`].
pub struct Taken {
    mailbox: PathBuf,
    messages: Vec<Message>,
    committed: bool,
}

impl std::ops::Deref for Taken {
    type Target = [Message];

    fn deref(&self) -> &[Message] {
        &self.messages
    }
}

impl Taken {
    pub fn commit(mut self) -> Vec<Message> {
        self.committed = true;
        std::mem::take(&mut self.messages)
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        if !self.committed {
            restore(&self.mailbox, &self.messages);
        }
    }
}

impl Mail {
    pub fn new(home: &Path) -> Self {
        Self {
            directory: home.join("mail"),
        }
    }

    /// Puts a letter into a mailbox, at a time since 1970. The message can be quiet although the
    /// letter was not.
    pub fn send(
        &self,
        mailbox: &str,
        letter: Letter<'_>,
        now: Duration,
    ) -> Result<Message, MailError> {
        self.send_for(mailbox, letter, Answer::Perhaps, now)
    }

    /// The same for a letter that something else comes back for.
    pub fn send_for(
        &self,
        mailbox: &str,
        letter: Letter<'_>,
        answer: Answer,
        now: Duration,
    ) -> Result<Message, MailError> {
        let is_plain = |letter: &char| !letter.is_control() || matches!(letter, '\n' | '\t');
        let text: String = letter.text.trim().chars().filter(is_plain).collect();
        match wire_size(&text) {
            0 => return Err(MailError::Empty),
            size if size > LONGEST => return Err(MailError::TooLong(size)),
            _ => {}
        }
        self.prune(now);
        let mailbox = self.directory.join(mailbox);
        let is_quiet =
            letter.is_quiet || (answer == Answer::Perhaps && is_burst(&mailbox, letter.from, now)?);
        let mut number = number(now);
        loop {
            let message = Message {
                id: format!("{number:x}"),
                from: letter.from.to_owned(),
                harness: letter.harness.map(str::to_owned),
                text: text.clone(),
                sent: now.as_secs(),
                is_quiet,
                to_project: letter.to_project,
                needs_no_answer: answer == Answer::Elsewhere,
            };
            if place(&mailbox, &message)? {
                return Ok(message);
            }
            // Another message came in the same millisecond.
            number += 1;
        }
    }

    /// The messages that nobody has read, the oldest first.
    pub fn unread(&self, mailbox: &str) -> io::Result<Vec<Message>> {
        let dir = self.directory.join(mailbox);
        messages(&dir, Some(&dir.join(READ)))
    }

    /// Reads the oldest messages that are wanted, as many as one hook can hand over that says this many
    /// bytes besides. That can be none, but a hook that says nothing else always has room for one.
    pub fn take(
        &self,
        mailbox: &str,
        besides: usize,
        is_wanted: impl Fn(&Message) -> bool,
    ) -> io::Result<Taken> {
        let mut room = FITS.saturating_sub(besides);
        let mut taken = Taken {
            mailbox: self.directory.join(mailbox),
            messages: Vec::new(),
            committed: false,
        };
        for message in self.unread(mailbox)?.into_iter().filter(is_wanted) {
            let size = wire_size(&message.text) + HEAD;
            if size > room {
                break;
            }
            // Another program may have been faster; if a second mark fails, still hand out what is marked.
            match self.mark(mailbox, &message.id) {
                Ok(true) => {
                    room -= size;
                    taken.messages.push(message);
                }
                Ok(false) => {}
                Err(_) if !taken.is_empty() => break,
                Err(error) => return Err(error),
            }
        }
        Ok(taken)
    }

    /// Marks a message as read. False when there is none with this id.
    pub fn acknowledge(&self, mailbox: &str, id: &str) -> io::Result<bool> {
        // An id comes from an agent, and becomes part of a path.
        let is_id = !id.is_empty() && id.chars().all(|letter| letter.is_ascii_hexdigit());
        let read = self.directory.join(mailbox).join(READ).join(file(id));
        Ok(is_id && (self.mark(mailbox, id)? || read.exists()))
    }

    /// True as long as nobody has read the message.
    pub fn is_unread(&self, mailbox: &str, id: &str) -> bool {
        let dir = self.directory.join(mailbox);
        let name = file(id);
        dir.join(&name).exists() && !dir.join(READ).join(name).exists()
    }

    /// Leaves it to another program to tell a session about a message.
    pub fn leave(&self, mailbox: &str, id: &str) -> io::Result<()> {
        let untold = self.directory.join(UNTOLD);
        let path = untold.join(format!("{mailbox}.{id}"));
        write_in(&untold, || fs::write(&path, ""))
    }

    /// Takes over what other programs have left, one after the other: a mailbox, and a message in it
    /// that nobody has read.
    pub fn take_over(&self) -> impl Iterator<Item = (String, Message)> {
        let mut untold: Vec<_> = entries(&self.directory.join(UNTOLD))
            .unwrap_or_default()
            .into_iter()
            .map(|p| (fs::metadata(&p).and_then(|m| m.modified()).ok(), p))
            .collect();
        untold.sort();
        untold.into_iter().filter_map(|(_, path)| {
            // Of several that try, only one can.
            fs::remove_file(&path).ok()?;
            let (mailbox, id) = path.file_name()?.to_str()?.split_once('.')?;
            if !self.is_unread(mailbox, id) {
                return None;
            }
            let message = fs::read(self.directory.join(mailbox).join(file(id))).ok()?;
            Some((mailbox.to_owned(), serde_json::from_slice(&message).ok()?))
        })
    }

    /// Moves a message to those that were read without replacing one already there.
    fn mark(&self, mailbox: &str, id: &str) -> io::Result<bool> {
        if !self.is_unread(mailbox, id) {
            return Ok(false);
        }
        let (dir, name) = (self.directory.join(mailbox), file(id));
        move_link(&dir.join(&name), &dir.join(READ), &name)
    }

    /// Removes what is too old, and the mailboxes that are empty then.
    fn prune(&self, now: Duration) {
        let oldest = number(now.saturating_sub(KEPT));
        for mailbox in entries(&self.directory).unwrap_or_default() {
            clear(&mailbox.join(READ), oldest);
            clear(&mailbox.join(REPORTED), oldest);
            handover::clear_moved(&mailbox.join(MOVED), oldest);
            clear(&mailbox, oldest);
        }
    }
}

pub(crate) fn claim_file(path: &Path) -> io::Result<bool> {
    match File::create_new(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

/// How many bytes an agent reads of a text. Each line gets a mark in front.
pub fn wire_size(text: &str) -> usize {
    text.len() + 2 * text.lines().count()
}

/// True when this sender has sent a lot lately.
fn is_burst(mailbox: &Path, from: &str, now: Duration) -> io::Result<bool> {
    let start = now.saturating_sub(BURST_TIME).as_secs();
    let read = mailbox.join(READ);
    let messages = [messages(mailbox, Some(&read))?, messages(&read, None)?].concat();
    let recent = messages
        .iter()
        .filter(|it| it.from == from && it.sent > start);
    Ok(recent.count() >= BURST)
}

/// A message is numbered by the millisecond in which it was sent.
fn number(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

pub(crate) fn file(id: &str) -> String {
    format!("{id}.json")
}

/// Puts the whole message in place in one step. False when another one has its number.
pub(crate) fn place(mailbox: &Path, message: &Message) -> io::Result<bool> {
    let name = file(&message.id);
    let path = mailbox.join(&name);
    let read = mailbox.join(READ).join(name);
    let bytes = serde_json::to_vec(message)?;
    write_in(mailbox, || {
        if read.exists() {
            return Ok(false);
        }
        let new = ork_home::beside(&path);
        let result = fs::write(&new, &bytes).and_then(|()| {
            let own = fs::metadata(&new)?;
            fs::hard_link(&new, &path).map(|()| (own.dev(), own.ino()))
        });
        let _ = fs::remove_file(&new);
        let own = match result {
            Ok(own) => own,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
            Err(error) => return Err(error),
        };
        match fs::metadata(&read) {
            Ok(found) if (found.dev(), found.ino()) != own => {
                let _ = fs::remove_file(&path);
                Ok(false)
            }
            Err(error) if !is_cleared(&error) => Err(error),
            _ => Ok(true),
        }
    })
}

fn move_link(from: &Path, to_dir: &Path, name: &str) -> io::Result<bool> {
    match handover::link_into(from, to_dir, name)? {
        handover::LinkOutcome::Linked => {
            let _ = fs::remove_file(from);
            Ok(true)
        }
        handover::LinkOutcome::Taken | handover::LinkOutcome::Gone => Ok(false),
    }
}

fn restore(mailbox: &Path, messages: &[Message]) {
    let read = mailbox.join(READ);
    for name in messages.iter().map(|m| file(&m.id)) {
        let _ = move_link(&read.join(&name), mailbox, &name);
    }
    let _ = fs::remove_dir(&read);
}

/// Creates a directory and writes into it, trying again when another program clears it away at
/// the same moment.
pub(crate) fn write_in<T>(
    directory: &Path,
    mut write: impl FnMut() -> io::Result<T>,
) -> io::Result<T> {
    let mut left = ATTEMPTS;
    loop {
        let result = create_directory(directory).and_then(|()| write());
        match result {
            Err(error) if left > 1 && is_cleared(&error) => left -= 1,
            result => return result,
        }
    }
}

fn create_directory(directory: &Path) -> io::Result<()> {
    ork_home::create_private(directory).map_err(|error| {
        let is_taken = directory.symlink_metadata().is_ok_and(|it| !it.is_dir());
        // The directory was there when `mkdir` failed, and gone when `create_private` looked. By
        // now another program may have created it again.
        if error.kind() == io::ErrorKind::AlreadyExists && !is_taken {
            io::ErrorKind::NotFound.into()
        } else {
            error
        }
    })
}

/// True when creating a file or directory may have raced with `remove_dir`. On macOS that can
/// fail with `InvalidInput` as well as `NotFound`.
fn is_cleared(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::InvalidInput
    )
}

/// The messages in a directory, the oldest first.
fn messages(directory: &Path, skip_read: Option<&Path>) -> io::Result<Vec<Message>> {
    let mut messages = Vec::new();
    for (_, path) in files(directory)? {
        if skip_read
            .zip(path.file_name())
            .is_some_and(|(read_dir, name)| read_dir.join(name).exists())
        {
            continue;
        }
        match fs::read(&path) {
            // One that another version of ork wrote must not hold up the rest.
            Ok(text) => messages.extend(serde_json::from_slice::<Message>(&text)),
            // Another program has just read it.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(messages)
}

/// The files of the messages in a directory with their numbers, the oldest first. Others are about to
/// become one.
pub(crate) fn files(directory: &Path) -> io::Result<Vec<(u64, PathBuf)>> {
    let number = |path: PathBuf| {
        let id = path.file_name()?.to_str()?.strip_suffix(".json")?;
        Some((u64::from_str_radix(id, 16).ok()?, path))
    };
    let mut files: Vec<_> = entries(directory)?.into_iter().filter_map(number).collect();
    files.sort();
    Ok(files)
}

/// Removes the messages before this number, and the directory if nothing is left in it.
fn clear(directory: &Path, oldest: u64) {
    let files = files(directory).unwrap_or_default();
    for (_, path) in files.iter().filter(|(id, _)| *id < oldest) {
        let _ = fs::remove_file(path);
    }
    if files.iter().all(|(id, _)| *id < oldest) {
        wait::clear_wait(directory);
    }
    let _ = fs::remove_dir(directory);
}

/// What is in a directory, if there is one.
pub(crate) fn entries(directory: &Path) -> io::Result<Vec<PathBuf>> {
    let list =
        fs::read_dir(directory).and_then(|entries| entries.map(|it| Ok(it?.path())).collect());
    match list {
        Ok(paths) => Ok(paths),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) if error.kind() == io::ErrorKind::InvalidInput && !directory.exists() => {
            Ok(Vec::new())
        }
        Err(error) => Err(ork_home::at(directory, &error)),
    }
}

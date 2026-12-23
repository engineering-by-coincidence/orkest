//! Messages from one agent session to another.
//!
//! Each session has a mailbox, a directory, and each message is a file in it. To read a message is to
//! move its file, and of two programs that try only one can. So nobody waits for a lock, and no
//! message is shown twice.

mod error;

use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use serde::{Deserialize, Serialize};

pub use crate::error::MailError;

/// How long a message is kept, whether it was read or not.
const KEPT: Duration = Duration::from_hours(7 * 24);

/// The most bytes in one message, with the marks that its lines get. A harness shows an agent only the
/// start of what a hook says when that is longer than about 10,000 bytes.
const LONGEST: usize = 6_000;

/// The most bytes that one hook hands over, with some room for the words around them.
const FITS: usize = 9_000;

/// About how many bytes say from whom a message is.
const HEAD: usize = 100;

/// Two agents could answer each other for ever. When one has sent the other this many messages within
/// this time, the ones that follow start no turn.
const BURST: usize = 8;
const BURST_TIME: Duration = Duration::from_mins(10);

/// The messages that were read, inside a mailbox.
const READ: &str = "read";

/// Beside the mailboxes: the messages of which their recipients do not know yet. Each is an empty file
/// that is called after the mailbox and the message.
const UNTOLD: &str = "untold";

/// The mailboxes of one ork home.
pub struct Mail {
    directory: PathBuf,
}

/// What a session sends.
#[derive(Clone, Copy)]
pub struct Letter<'a> {
    /// The name and the harness of the session that sends it.
    pub from: &'a str,
    pub harness: &'a str,
    pub text: &'a str,
    pub is_quiet: bool,
}

/// A message in a mailbox.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Message {
    pub id: String,
    pub from: String,
    pub harness: String,
    pub text: String,
    /// When it was sent, in seconds since 1970.
    pub sent: u64,
    /// True when it starts no turn and keeps none going.
    pub is_quiet: bool,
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
        let is_plain = |letter: &char| !letter.is_control() || matches!(letter, '\n' | '\t');
        let text: String = letter.text.trim().chars().filter(is_plain).collect();
        match size(&text) {
            0 => return Err(MailError::Empty),
            size if size > LONGEST => return Err(MailError::TooLong(size)),
            _ => {}
        }
        self.prune(now);
        let mailbox = self.directory.join(mailbox);
        let is_quiet = letter.is_quiet || is_burst(&mailbox, letter.from, now)?;
        let mut number = number(now);
        loop {
            let message = Message {
                id: format!("{number:x}"),
                from: letter.from.to_owned(),
                harness: letter.harness.to_owned(),
                text: text.clone(),
                sent: now.as_secs(),
                is_quiet,
            };
            ork_home::create_private(&mailbox)?;
            match place(&mailbox, &message) {
                // Another message came in the same millisecond.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
                // Another program has cleared the directory away, because it was empty.
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                result => return Ok(result.map(|()| message)?),
            }
        }
    }

    /// The messages that nobody has read, the oldest first.
    pub fn unread(&self, mailbox: &str) -> io::Result<Vec<Message>> {
        messages(&self.directory.join(mailbox))
    }

    /// Reads the oldest messages that are wanted, as many as one hook can hand over that says this many
    /// bytes besides. That can be none, but a hook that says nothing else always has room for one.
    pub fn take(
        &self,
        mailbox: &str,
        besides: usize,
        is_wanted: impl Fn(&Message) -> bool,
    ) -> io::Result<Vec<Message>> {
        let mut room = FITS.saturating_sub(besides);
        let mut taken = Vec::new();
        for message in self.unread(mailbox)?.into_iter().filter(is_wanted) {
            let size = size(&message.text) + HEAD;
            if size > room {
                break;
            }
            // Another program may have been faster.
            if self.mark(mailbox, &message.id)? {
                room -= size;
                taken.push(message);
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
        self.directory.join(mailbox).join(file(id)).exists()
    }

    /// Leaves it to another program to tell a session about a message.
    pub fn leave(&self, mailbox: &str, id: &str) -> io::Result<()> {
        let untold = self.directory.join(UNTOLD);
        ork_home::create_private(&untold)?;
        fs::write(untold.join(format!("{mailbox}.{id}")), "")
    }

    /// Takes over what other programs have left, one after the other: a mailbox, and a message in it
    /// that nobody has read.
    pub fn take_over(&self) -> impl Iterator<Item = (String, Message)> {
        let untold = entries(&self.directory.join(UNTOLD)).unwrap_or_default();
        untold.into_iter().filter_map(|path| {
            // Of several that try, only one can.
            fs::remove_file(&path).ok()?;
            let (mailbox, id) = path.file_name()?.to_str()?.split_once('.')?;
            let message = fs::read(self.directory.join(mailbox).join(file(id))).ok()?;
            Some((mailbox.to_owned(), serde_json::from_slice(&message).ok()?))
        })
    }

    /// Hands over a mailbox, and what waits to wake its owner, to a new session that takes its place.
    pub fn hand_over(&self, from: &str, to: &str) -> io::Result<()> {
        if from == to {
            return Ok(());
        }
        let (from_dir, to_dir) = (self.directory.join(from), self.directory.join(to));
        move_messages(&from_dir.join(READ), &to_dir.join(READ))?;
        move_messages(&from_dir, &to_dir)?;
        let untold = self.directory.join(UNTOLD);
        let prefix = format!("{from}.");
        for path in entries(&untold)? {
            let name = path.file_name().and_then(|it| it.to_str());
            let Some(id) = name.and_then(|name| name.strip_prefix(&prefix)) else {
                continue;
            };
            move_one(&path, &untold.join(format!("{to}.{id}")))?;
        }
        Ok(())
    }

    /// Moves a message to those that were read. False when it was not there.
    fn mark(&self, mailbox: &str, id: &str) -> io::Result<bool> {
        let name = file(id);
        let message = self.directory.join(mailbox).join(&name);
        let read = self.directory.join(mailbox).join(READ);
        while self.is_unread(mailbox, id) {
            ork_home::create_private(&read)?;
            match fs::rename(&message, read.join(&name)) {
                // Another program has moved it, or has cleared the directory away while it was empty.
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                result => return result.map(|()| true),
            }
        }
        Ok(false)
    }

    /// Removes what is too old, and the mailboxes that are empty then.
    fn prune(&self, now: Duration) {
        let oldest = number(now.saturating_sub(KEPT));
        for mailbox in entries(&self.directory).unwrap_or_default() {
            clear(&mailbox.join(READ), oldest);
            clear(&mailbox, oldest);
        }
    }
}

/// How many bytes an agent reads of a text. Each line gets a mark in front.
fn size(text: &str) -> usize {
    text.len() + 2 * text.lines().count()
}

/// True when this sender has sent a lot lately.
fn is_burst(mailbox: &Path, from: &str, now: Duration) -> io::Result<bool> {
    let start = now.saturating_sub(BURST_TIME).as_secs();
    let messages = [messages(mailbox)?, messages(&mailbox.join(READ))?].concat();
    let recent = messages
        .iter()
        .filter(|it| it.from == from && it.sent > start);
    Ok(recent.count() >= BURST)
}

/// A message is numbered by the millisecond in which it was sent.
fn number(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

fn file(id: &str) -> String {
    format!("{id}.json")
}

/// Puts the whole message in place in one step. Fails when another one has its number.
fn place(mailbox: &Path, message: &Message) -> io::Result<()> {
    let name = file(&message.id);
    if mailbox.join(READ).join(&name).exists() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let path = mailbox.join(name);
    let new = ork_home::beside(&path);
    let result =
        fs::write(&new, serde_json::to_vec(message)?).and_then(|()| fs::hard_link(&new, path));
    let _ = fs::remove_file(&new);
    result
}

/// The messages in a directory, the oldest first.
fn messages(directory: &Path) -> io::Result<Vec<Message>> {
    let mut messages = Vec::new();
    for (_, path) in files(directory)? {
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
fn files(directory: &Path) -> io::Result<Vec<(u64, PathBuf)>> {
    let number = |path: PathBuf| {
        let id = path.file_name()?.to_str()?.strip_suffix(".json")?;
        Some((u64::from_str_radix(id, 16).ok()?, path))
    };
    let mut files: Vec<_> = entries(directory)?.into_iter().filter_map(number).collect();
    files.sort();
    Ok(files)
}

/// Moves every message file in one directory into another, and removes the first if it is empty then.
fn move_messages(from: &Path, to: &Path) -> io::Result<()> {
    let files = files(from)?;
    if files.is_empty() {
        return Ok(());
    }
    ork_home::create_private(to)?;
    for (_, path) in files {
        let Some(name) = path.file_name() else {
            continue;
        };
        move_one(&path, &to.join(name))?;
    }
    let _ = fs::remove_dir(from);
    Ok(())
}

fn move_one(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result.map_err(|error| ork_home::at(from, &error)),
    }
}

/// Removes the messages before this number, and the directory if nothing is left in it.
fn clear(directory: &Path, oldest: u64) {
    let files = files(directory).unwrap_or_default();
    for (_, path) in files.iter().filter(|(id, _)| *id < oldest) {
        let _ = fs::remove_file(path);
    }
    let _ = fs::remove_dir(directory);
}

/// What is in a directory, if there is one.
fn entries(directory: &Path) -> io::Result<Vec<PathBuf>> {
    match fs::read_dir(directory) {
        Ok(entries) => entries.map(|entry| Ok(entry?.path())).collect(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(ork_home::at(directory, &error)),
    }
}

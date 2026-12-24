//! Handing a mailbox and its pending wakes over to a replacement session without losing,
//! duplicating, or overwriting messages.

use std::collections::BTreeMap;
use std::fs::{self, File, TryLockError};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::{Duration, Instant};
use std::{io, thread};

use crate::{
    MOVED, Mail, Message, READ, REPORTED, UNTOLD, claim_file, entries, file, files, place, write_in,
};

impl Mail {
    /// Hands over a mailbox, and what waits to wake its owner, to a new session that takes its
    /// place. Returns any message ids that had to be renumbered (`old_id -> new_id`).
    pub fn hand_over(&self, from: &str, to: &str) -> io::Result<BTreeMap<String, String>> {
        if from == to {
            return Ok(BTreeMap::new());
        }
        let (from_dir, to_dir) = (self.directory.join(from), self.directory.join(to));
        let untold = self.directory.join(UNTOLD);
        let mut renumbered = hand_over_mailbox(&from_dir, &to_dir, &untold, from, to)?;
        for (old_id, new_id) in read_moved(&to_dir.join(MOVED), from)? {
            renumbered.entry(old_id).or_insert(new_id);
        }
        hand_over_untold(&untold, from, to, &renumbered)?;
        Ok(renumbered)
    }
}

fn hand_over_mailbox(
    from_dir: &Path,
    to_dir: &Path,
    untold: &Path,
    from: &str,
    to: &str,
) -> io::Result<BTreeMap<String, String>> {
    let Some(_guard) = lock_directory(from_dir)? else {
        return Ok(BTreeMap::new());
    };
    let mut renumbered = read_moved(&to_dir.join(MOVED), from)?;
    move_read(&from_dir.join(READ), to_dir)?;
    for (number, path) in files(from_dir)? {
        let Some((old_id, _)) = id_and_name(&path) else {
            continue;
        };
        if already_placed(&path, &old_id, to_dir, &renumbered) {
            let final_id = renumbered
                .get(&old_id)
                .map_or(old_id.as_str(), String::as_str);
            forward_one_untold(untold, (from, &old_id), (to, final_id))?;
            let _ = fs::remove_file(&path);
            continue;
        }
        let placed_new = move_one_unread(number, &path, to_dir, (untold, from, to))?;
        if let Some((old_id, new_id)) = placed_new {
            renumbered.insert(old_id, new_id);
        }
    }
    move_reported(
        &from_dir.join(REPORTED),
        &to_dir.join(REPORTED),
        &renumbered,
    )?;
    move_history(&from_dir.join(MOVED), &to_dir.join(MOVED), &renumbered)?;
    let _ = fs::remove_dir(from_dir);
    Ok(renumbered)
}

const LOCK_WAIT: Duration = Duration::from_millis(200);
const LOCK_PAUSE: Duration = Duration::from_millis(5);

/// Locks a directory if it exists, waiting at most 200 ms so a stopped holder cannot stall hooks.
pub(crate) fn lock_directory(path: &Path) -> io::Result<Option<File>> {
    let deadline = Instant::now() + LOCK_WAIT;
    loop {
        let directory = match File::open(path) {
            Ok(directory) => directory,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(ork_home::at(path, &error)),
        };
        acquire_lock(&directory, path, deadline)?;
        let Ok(current) = fs::metadata(path) else {
            if Instant::now() >= deadline {
                return Err(ork_home::at(
                    path,
                    &io::Error::from(io::ErrorKind::WouldBlock),
                ));
            }
            continue;
        };
        let locked = directory
            .metadata()
            .map_err(|error| ork_home::at(path, &error))?;
        if (locked.dev(), locked.ino()) == (current.dev(), current.ino()) {
            return Ok(Some(directory));
        }
        if Instant::now() >= deadline {
            return Err(ork_home::at(
                path,
                &io::Error::from(io::ErrorKind::WouldBlock),
            ));
        }
    }
}

fn acquire_lock(directory: &File, path: &Path, deadline: Instant) -> io::Result<()> {
    loop {
        match directory.try_lock() {
            Ok(()) => return Ok(()),
            Err(TryLockError::WouldBlock) => {
                let now = Instant::now();
                if now >= deadline {
                    let busy = io::Error::from(io::ErrorKind::WouldBlock);
                    return Err(ork_home::at(path, &busy));
                }
                thread::sleep(LOCK_PAUSE.min(deadline.saturating_duration_since(now)));
            }
            Err(TryLockError::Error(error)) => return Err(ork_home::at(path, &error)),
        }
    }
}

fn move_one_unread(
    mut number: u64,
    path: &Path,
    to_dir: &Path,
    route: (&Path, &str, &str),
) -> io::Result<Option<(String, String)>> {
    let (untold, from, to) = route;
    let Some((old_id, name)) = id_and_name(path) else {
        return Ok(None);
    };
    if !to_dir.join(READ).join(&name).exists() {
        match link_into(path, to_dir, &name)? {
            LinkOutcome::Linked
                if !to_dir.join(READ).join(&name).exists()
                    || same_inode(path, &to_dir.join(READ).join(&name)) =>
            {
                forward_one_untold(untold, (from, &old_id), (to, &old_id))?;
                let _ = fs::remove_file(path);
                return Ok(None);
            }
            LinkOutcome::Linked => {
                let _ = fs::remove_file(to_dir.join(&name));
            }
            LinkOutcome::Gone => return Ok(None),
            LinkOutcome::Taken if same_inode(path, &to_dir.join(&name)) => {
                forward_one_untold(untold, (from, &old_id), (to, &old_id))?;
                let _ = fs::remove_file(path);
                return Ok(None);
            }
            LinkOutcome::Taken => {}
        }
    }
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(ork_home::at(path, &error)),
    };
    let Ok(mut message) = serde_json::from_slice::<Message>(&bytes) else {
        let _ = fs::remove_file(path);
        return Ok(None);
    };
    let new_id = loop {
        number = number.saturating_add(1);
        message.id = format!("{number:x}");
        if place(to_dir, &message)? {
            break message.id;
        }
    };
    note_moved(&to_dir.join(MOVED), from, &old_id, &new_id)?;
    forward_one_untold(untold, (from, &old_id), (to, &new_id))?;
    let _ = fs::remove_file(path);
    Ok(Some((old_id, new_id)))
}

fn already_placed(
    source: &Path,
    old_id: &str,
    to_dir: &Path,
    renumbered: &BTreeMap<String, String>,
) -> bool {
    let direct = file(old_id);
    if same_inode(source, &to_dir.join(&direct))
        || same_inode(source, &to_dir.join(READ).join(&direct))
    {
        return true;
    }
    let Some(new_id) = renumbered.get(old_id) else {
        return false;
    };
    let moved = file(new_id);
    to_dir.join(&moved).exists() || to_dir.join(READ).join(&moved).exists()
}

fn same_inode(left: &Path, right: &Path) -> bool {
    let (Ok(left), Ok(right)) = (fs::metadata(left), fs::metadata(right)) else {
        return false;
    };
    (left.dev(), left.ino()) == (right.dev(), right.ino())
}

fn forward_one_untold(untold: &Path, from: (&str, &str), to: (&str, &str)) -> io::Result<()> {
    let source = untold.join(format!("{}.{}", from.0, from.1));
    if !source.exists() {
        return Ok(());
    }
    let target = untold.join(format!("{}.{}", to.0, to.1));
    write_in(untold, || claim_file(&target))?;
    let _ = fs::remove_file(&source);
    Ok(())
}

fn move_read(from_read: &Path, to_dir: &Path) -> io::Result<()> {
    let list = files(from_read)?;
    if list.is_empty() {
        let _ = fs::remove_dir(from_read);
        return Ok(());
    }
    let to_read = to_dir.join(READ);
    for (number, path) in list {
        move_one_read(number, &path, to_dir, &to_read)?;
    }
    let _ = fs::remove_dir(from_read);
    Ok(())
}

fn move_one_read(mut number: u64, path: &Path, to_dir: &Path, to_read: &Path) -> io::Result<()> {
    let Some((_, name)) = id_and_name(path) else {
        return Ok(());
    };
    if !to_dir.join(&name).exists() {
        match link_into(path, to_read, &name)? {
            LinkOutcome::Linked | LinkOutcome::Gone => {
                let _ = fs::remove_file(path);
                return Ok(());
            }
            LinkOutcome::Taken => {}
        }
    }
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(ork_home::at(path, &error)),
    };
    let Ok(mut message) = serde_json::from_slice::<Message>(&bytes) else {
        let _ = fs::remove_file(path);
        return Ok(());
    };
    loop {
        number = number.saturating_add(1);
        message.id = format!("{number:x}");
        let candidate = file(&message.id);
        if !to_dir.join(&candidate).exists() && place_raw(to_read, &candidate, &message)? {
            let _ = fs::remove_file(path);
            return Ok(());
        }
    }
}

fn place_raw(directory: &Path, name: &str, message: &Message) -> io::Result<bool> {
    let target = directory.join(name);
    let bytes = serde_json::to_vec(message)?;
    write_in(directory, || {
        let temp = ork_home::beside(&target);
        let linked = fs::write(&temp, &bytes).and_then(|()| fs::hard_link(&temp, &target));
        let _ = fs::remove_file(&temp);
        match linked {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            Err(error) => Err(error),
        }
    })
}

fn move_reported(
    from_reported: &Path,
    to_reported: &Path,
    renumbered: &BTreeMap<String, String>,
) -> io::Result<()> {
    let list = files(from_reported)?;
    if list.is_empty() {
        let _ = fs::remove_dir(from_reported);
        return Ok(());
    }
    for (_, path) in list {
        if let Some((old_id, _)) = id_and_name(&path) {
            let id = renumbered.get(&old_id).unwrap_or(&old_id);
            write_in(to_reported, || claim_file(&to_reported.join(file(id))))?;
            let _ = fs::remove_file(&path);
        }
    }
    let _ = fs::remove_dir(from_reported);
    Ok(())
}

fn move_history(
    from_moved: &Path,
    to_moved: &Path,
    renumbered: &BTreeMap<String, String>,
) -> io::Result<()> {
    let list = entries(from_moved)?;
    if list.is_empty() {
        let _ = fs::remove_dir(from_moved);
        return Ok(());
    }
    for path in list {
        let Some(name) = path.file_name().and_then(|it| it.to_str()) else {
            continue;
        };
        if let Ok(mid) = fs::read_to_string(&path) {
            let mid = mid.trim();
            let final_id = renumbered.get(mid).map_or(mid, String::as_str);
            let target = to_moved.join(name);
            write_in(to_moved, || ork_home::replace(&target, final_id.as_bytes()))?;
        }
        let _ = fs::remove_file(&path);
    }
    let _ = fs::remove_dir(from_moved);
    Ok(())
}

fn hand_over_untold(
    untold: &Path,
    from: &str,
    to: &str,
    renumbered: &BTreeMap<String, String>,
) -> io::Result<()> {
    let Some(_guard) = lock_directory(untold)? else {
        return Ok(());
    };
    let prefix = format!("{from}.");
    for path in entries(untold)? {
        let name = path.file_name().and_then(|it| it.to_str());
        let Some(old_id) = name.and_then(|name| name.strip_prefix(&prefix)) else {
            continue;
        };
        let new_id = renumbered.get(old_id).map_or(old_id, String::as_str);
        let target = untold.join(format!("{to}.{new_id}"));
        write_in(untold, || claim_file(&target))?;
        let _ = fs::remove_file(&path);
    }
    Ok(())
}

fn note_moved(moved: &Path, from: &str, old_id: &str, new_id: &str) -> io::Result<()> {
    let target = moved.join(format!("{from}.{old_id}"));
    write_in(moved, || ork_home::replace(&target, new_id.as_bytes()))
}

fn read_moved(moved: &Path, from: &str) -> io::Result<BTreeMap<String, String>> {
    let prefix = format!("{from}.");
    let mut map = BTreeMap::new();
    for path in entries(moved)? {
        let name = path.file_name().and_then(|it| it.to_str());
        let Some(old_id) = name.and_then(|it| it.strip_prefix(&prefix)) else {
            continue;
        };
        if let Ok(new_id) = fs::read_to_string(&path) {
            let new_id = new_id.trim();
            if !new_id.is_empty() {
                map.insert(old_id.to_owned(), new_id.to_owned());
            }
        }
    }
    Ok(map)
}

pub(crate) fn clear_moved(directory: &Path, oldest: u64) {
    for path in entries(directory).unwrap_or_default() {
        let is_expired = path
            .file_name()
            .and_then(|it| it.to_str())
            .and_then(|name| name.rsplit_once('.'))
            .and_then(|(_, id)| u64::from_str_radix(id, 16).ok())
            .is_some_and(|id| id < oldest);
        if is_expired {
            let _ = fs::remove_file(path);
        }
    }
    let _ = fs::remove_dir(directory);
}

pub(crate) enum LinkOutcome {
    Linked,
    Taken,
    Gone,
}

pub(crate) fn link_into(source: &Path, directory: &Path, name: &str) -> io::Result<LinkOutcome> {
    let target = directory.join(name);
    write_in(directory, || match fs::hard_link(source, &target) {
        Ok(()) => Ok(LinkOutcome::Linked),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(LinkOutcome::Taken),
        Err(error) if error.kind() == io::ErrorKind::NotFound && !source.exists() => {
            Ok(LinkOutcome::Gone)
        }
        Err(error) => Err(error),
    })
}

fn id_and_name(path: &Path) -> Option<(String, String)> {
    let name = path.file_name()?.to_str()?;
    let id = name.strip_suffix(".json")?;
    Some((id.to_owned(), name.to_owned()))
}

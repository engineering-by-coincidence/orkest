//! Machine-wide scheduling for builds, tests and checks.
//!
//! Independent peers share a lock that drains before exclusive work. The OS releases
//! both locks on exit, so a crash cannot leave the gate shut.

mod benchmark;
mod capacity;
mod exclusion;
mod history;
mod kind;
mod logs;
mod peers;
mod policy;
mod quiet;
mod run;
mod schedule;
mod shell;
mod tools;
mod trends;

use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use ork_home::{at, create_private};
use serde::{Deserialize, Serialize};

pub use crate::benchmark::Plan;
pub use crate::capacity::Sample;
pub use crate::exclusion::Exclusion;
use crate::history::Measurement;
pub use crate::history::{Recent, Waiting};
pub use crate::kind::{Kind, Plain, commands, during_pause, heavy, kind, summary, unexpected_task};
pub use crate::logs::Log;
pub use crate::policy::Policy;
pub use crate::quiet::{Checkpoint, Handoff, Quiet};
pub use crate::run::{Streams, run};
pub use crate::trends::Report;

/// Runs beside the command and shares the lock, so that the gate stays shut until the command has
/// ended, even if this process is killed. Ctrl-C reaches all three, so this ignores it, and the
/// command gets three seconds to end by itself. While this process lives, the command has not been
/// waited for, so its process id cannot be reused; once this process dies, checking at once and
/// every tenth of a second ends before the id can go to another process.
const WATCH: &str = r#"
exec 3>&2 2>/dev/null
trap '' HUP INT QUIT TERM
pid=$0
read -r _
kill -0 "$pid" || exit 0
tenths=0
while /bin/sleep 0.1 && kill -0 "$pid" && [ $tenths -lt 90 ]; do
    tenths=$((tenths + 1))
    case $tenths in
        30) kill -TERM "$pid" ;;
        80) kill -KILL "$pid" ;;
    esac
done
"#;

/// The gate of one ork home.
#[derive(Clone)]
pub struct Gate {
    directory: PathBuf,
}

/// Who is inside the gate, for those who wait.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Holder {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclusion: Option<Exclusion>,
    pub pid: u32,
    pub command: String,
    pub directory: PathBuf,
}

impl fmt::Display for Holder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let directory = self.directory.display();
        let Self { pid, command, .. } = self;
        write!(formatter, "\"{command}\" in {directory}")?;
        if let Some(harness) = &self.harness {
            write!(formatter, " [{harness}]")?;
        }
        if let Some(cause) = self.exclusion {
            write!(formatter, " [exclusive: {cause}]")?;
        }
        write!(formatter, " (process {pid})")
    }
}

/// Whether somebody is inside the gate. One whose sandbox forbids writing leaves no name.
#[derive(Debug, Default, Serialize)]
pub struct Inside {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sampling: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handoff_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quiet: Option<Quiet>,
    pub is_taken: bool,
    pub holder: Option<Holder>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub companion: Option<Holder>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub peers: Vec<Holder>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<Waiting>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recent: Option<Recent>,
}

/// The right to run a heavy command. It ends when this value is dropped, or with the command if this
/// process is killed.
pub struct Turn {
    peer: Option<peers::Peer>,
    lock: File,
    watch: Option<Child>,
    sharing: Option<File>,
    measurement: Option<Measurement>,
}

impl Gate {
    pub fn new(home: &Path) -> Self {
        Self {
            directory: home.join("gate"),
        }
    }

    /// Creates the lock file. A command in a sandbox may not be able to, and can still use it.
    pub fn prepare(&self) -> io::Result<()> {
        self.open("lock").map(drop)
    }

    /// Checks both turns without trusting a name left by a dead process.
    fn locks(&self) -> io::Result<Inside> {
        let mut inside = Inside::default();
        for name in ["lock", "check"] {
            let path = self.directory.join(name);
            let mut lock = match File::open(&path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                lock => lock.map_err(|error| at(&path, &error))?,
            };
            if !taken(&lock)? {
                continue;
            }
            inside.is_taken = true;
            if inside.holder.is_none() {
                inside.holder = read(&mut lock);
            } else {
                inside.companion = read(&mut lock);
            }
        }
        Ok(inside)
    }

    fn holders(&self) -> io::Result<Inside> {
        let mut inside = self.locks()?;
        inside.peers = self.peers(false)?;
        if !inside.peers.is_empty() {
            inside.is_taken = true;
            if inside.holder.is_none() {
                inside.holder = inside.peers.pop();
            }
        }
        Ok(inside)
    }

    /// Whether this process is inside, or may be: a holder whose sandbox forbids writing has no name.
    pub fn holds(&self, pid: u32) -> bool {
        self.locks().is_ok_and(|inside| match inside.holder {
            Some(holder) => {
                holder.pid == pid || inside.companion.is_some_and(|check| check.pid == pid)
            }
            None => inside.is_taken && self.is_nameless(),
        }) || self.peer_active(pid)
    }

    /// True for a holder that could not write its name. One that still drains the checks says so.
    fn is_nameless(&self) -> bool {
        let lock = File::open(self.directory.join("lock"));
        lock.is_ok_and(|lock| {
            taken(&lock).unwrap_or(false) && lock.metadata().is_ok_and(|it| it.len() == 0)
        })
    }

    pub fn inside(&self) -> io::Result<Inside> {
        let handoff = self.handoff()?;
        Ok(Inside {
            sampling: self.reserved("sampling")?,
            handoff_ms: handoff.since_ms,
            quiet: self.quiet_for(&handoff)?,
            queue: self.queue(),
            recent: self.recent(),
            ..self.holders()?
        })
    }

    /// A sandbox that forbids writing can still lock a file it can read.
    fn open(&self, name: &str) -> io::Result<File> {
        let path = self.directory.join(name);
        // Without the directory, opening the file fails and says why.
        let _ = create_private(&self.directory);
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .or_else(|refused| File::open(&path).map_err(|_| refused))
            .map_err(|error| at(&path, &error))
    }

    /// A new file for the output of one run. The oldest ones are removed.
    pub fn log(&self) -> io::Result<Log> {
        let writer = self.open("history")?;
        writer.lock()?;
        let directory = self.directory.join("logs");
        create_private(&directory)?;
        Log::create(&directory)
    }
}

impl Turn {
    /// Keeps the gate shut until this command has ended. The command itself does not get the lock,
    /// because something that it leaves in the background would keep it.
    fn watch(&mut self, command: &Child) {
        let watch = |lock| {
            // Keep a peer visible until the watchdog has stopped its orphaned command.
            let (out, err) = match &self.peer {
                Some(peer) => (peer.marker.try_clone()?, Stdio::from(lock)),
                None => (lock, Stdio::null()),
            };
            Command::new("/bin/sh")
                .args(["-c", WATCH, &command.id().to_string()])
                .stdin(Stdio::piped())
                .stdout(out)
                .stderr(err)
                .spawn()
        };
        // If this fails, the command runs all the same.
        self.watch = self.lock.try_clone().and_then(watch).ok();
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        // Revoke sharing before handing the primary lock to its successor.
        drop(self.sharing.take());
        // The next holder writes its own entry; this only keeps a stale one from being shown.
        if self.peer.take().is_none() {
            let _ = self.lock.set_len(0);
        }
        // This releases it for the one that watches too, so nobody has to wait for that.
        let _ = self.lock.unlock();
        if let Some(watch) = &mut self.watch {
            let _ = watch.kill().and_then(|()| watch.wait());
        }
    }
}

fn taken(file: &File) -> io::Result<bool> {
    match file.try_lock_shared() {
        Ok(()) => file.unlock().map(|()| false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

fn sign(lock: &mut File, holder: &impl Serialize) -> io::Result<()> {
    lock.set_len(0)?;
    lock.rewind()?;
    lock.write_all(&serde_json::to_vec(holder)?)
}

fn read<T: serde::de::DeserializeOwned>(lock: &mut File) -> Option<T> {
    lock.rewind().ok()?;
    let mut text = String::new();
    lock.read_to_string(&mut text).ok()?;
    serde_json::from_str(&text).ok()
}

//! What others can do about a run: look on, and tell the worker something.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use ork_home::{at, replace};

use crate::{ADDITION, EVENTS, Event, LOG, PAUSE, RunError, Runs, TAKEN, is_going_on};

/// Whoever has something to tell holds this, so that no text takes the place of another one.
const TURN: &str = "addition.lock";

/// Longest an unclaimed addition waits before the sender takes it back.
const CLAIM_WAIT: Duration = Duration::from_secs(5);

/// Longest a claimed addition waits for the resumed CLI's first output line.
const HANDOVER_WAIT: Duration = Duration::from_secs(12);

/// How a steering request left the run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Steered {
    /// The worker was interrupted and its resumed CLI has begun to work on the text.
    Arrived,
    /// The supervisor claimed the text and is still interrupting the worker to hand it over.
    Interrupting,
}

/// A look at a run that can be repeated. Each one returns only what is new.
pub struct Watch {
    directory: PathBuf,
    log: BufReader<File>,
    events: Option<BufReader<File>>,
    /// The start of an event whose end is not written yet.
    part: Vec<u8>,
}

/// What is new in a run.
#[derive(Debug, Default)]
pub struct Seen {
    pub log: String,
    pub events: Vec<Event>,
    pub goes_on: bool,
}

impl Watch {
    pub fn look(&mut self) -> io::Result<Seen> {
        // Both are read after this question, so nothing at their end is missed.
        let goes_on = is_going_on(&self.directory);
        let mut raw = Vec::new();
        while self.log.read_until(b'\n', &mut raw)? > 0 {}
        let mut events = Vec::new();
        while let Some(file) = &mut self.events
            && file.read_until(b'\n', &mut self.part)? > 0
        {
            if self.part.ends_with(b"\n") {
                // One that makes no sense was written by another version, and is left out.
                events.extend(serde_json::from_slice(&self.part));
                self.part.clear();
            }
        }
        Ok(Seen {
            log: String::from_utf8_lossy(&raw).into_owned(),
            events,
            goes_on,
        })
    }
}

impl Runs {
    /// Begins to look at a run from its start.
    pub fn watch(&self, id: u32) -> io::Result<Watch> {
        let directory = self.path(id);
        let path = directory.join(LOG);
        let log = File::open(&path).map_err(|error| at(&path, &error))?;
        let events = File::open(directory.join(EVENTS)).ok();
        Ok(Watch {
            directory,
            log: BufReader::new(log),
            events: events.map(BufReader::new),
            part: Vec::new(),
        })
    }

    /// Passes on the log of a run, line by line, until the run has ended or `show` says that
    /// nobody looks any more.
    pub fn follow(&self, id: u32, mut show: impl FnMut(&str) -> bool) -> io::Result<()> {
        let mut watch = self.watch(id)?;
        loop {
            let seen = watch.look()?;
            if !show(&seen.log) || !seen.goes_on {
                return Ok(());
            }
            thread::sleep(PAUSE);
        }
    }

    /// Interrupts the worker of a run to tell it something.
    pub fn steer(&self, id: u32, text: &str) -> Result<Steered, RunError> {
        self.find(id)?;
        let directory = self.path(id);
        let turn = File::create(directory.join(TURN)).map_err(RunError::Tell)?;
        turn.lock().map_err(RunError::Tell)?;
        if !is_going_on(&directory) {
            return Err(RunError::HasEnded(id));
        }
        let (addition, taken) = (directory.join(ADDITION), directory.join(TAKEN));
        replace(&addition, text.as_bytes()).map_err(RunError::Tell)?;
        let started = Instant::now();
        loop {
            let unclaimed = addition.exists();
            let in_hand = taken.exists();
            if !unclaimed && !in_hand {
                return Ok(Steered::Arrived);
            }
            if !is_going_on(&directory) {
                return self.ended_while_steering(id, &addition, &taken);
            }
            if unclaimed && started.elapsed() >= CLAIM_WAIT {
                return match fs::remove_file(&addition) {
                    Ok(()) => Err(RunError::NotDelivered(id)),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    Err(e) => Err(RunError::Tell(at(&addition, &e))),
                };
            }
            if !unclaimed && started.elapsed() >= HANDOVER_WAIT {
                return Ok(Steered::Interrupting);
            }
            thread::sleep(PAUSE);
        }
    }

    fn ended_while_steering(
        &self,
        id: u32,
        addition: &Path,
        taken: &Path,
    ) -> Result<Steered, RunError> {
        let removed = fs::remove_file(addition).is_ok();
        if !removed && !taken.exists() {
            return Ok(Steered::Arrived);
        }
        Err(match self.find(id).ok().and_then(|record| record.failure) {
            Some(reason) => RunError::Failed(id, reason),
            None => RunError::NotDelivered(id),
        })
    }
}

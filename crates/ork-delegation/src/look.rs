//! What others can do about a run: look on, and tell the worker something.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader};
use std::thread;
use std::time::{Duration, Instant};

use ork_home::{at, replace};

use crate::{ADDITION, LOG, PAUSE, RunError, Runs, is_going_on};

/// Whoever has something to tell holds this, so that no text takes the place of another one.
const TURN: &str = "addition.lock";

/// How long `steer` waits for the resumed CLI to start before saying the text is still waiting.
const STEER_WAIT: Duration = Duration::from_secs(5);

/// How a steering request left the run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Steered {
    /// The worker was interrupted and its resumed CLI has started with the addition.
    Arrived,
    /// The addition is on file and waiting to be delivered as soon as the worker can resume.
    Waiting,
}

impl Runs {
    /// Passes on the log of a run, line by line, until the run has ended or `show` says that
    /// nobody looks any more.
    pub fn follow(&self, id: u32, mut show: impl FnMut(&str) -> bool) -> io::Result<()> {
        let directory = self.path(id);
        let path = directory.join(LOG);
        let file = File::open(&path).map_err(|error| at(&path, &error))?;
        let mut log = BufReader::new(file);
        loop {
            // The log is read after this question, so nothing at its end is missed.
            let is_going_on = is_going_on(&directory);
            let mut raw = Vec::new();
            while log.read_until(b'\n', &mut raw)? > 0 {}
            let news = String::from_utf8_lossy(&raw);
            if !show(&news) || !is_going_on {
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
        let path = directory.join(ADDITION);
        let combined = match fs::read_to_string(&path) {
            Ok(existing) if existing == text => existing,
            Ok(existing) if !existing.is_empty() => format!("{existing}\n\n{text}"),
            _ => text.to_owned(),
        };
        replace(&path, combined.as_bytes()).map_err(RunError::Tell)?;
        let deadline = Instant::now() + STEER_WAIT;
        while path.exists() {
            if !is_going_on(&directory) {
                return self.ended_while_steering(id, &path);
            }
            if Instant::now() >= deadline {
                return Ok(Steered::Waiting);
            }
            thread::sleep(PAUSE);
        }
        Ok(Steered::Arrived)
    }

    fn ended_while_steering(&self, id: u32, path: &std::path::Path) -> Result<Steered, RunError> {
        if fs::remove_file(path).is_err() {
            return Ok(Steered::Arrived);
        }
        Err(match self.find(id).ok().and_then(|record| record.failure) {
            Some(reason) => RunError::Failed(id, reason),
            None => RunError::HasEnded(id),
        })
    }
}

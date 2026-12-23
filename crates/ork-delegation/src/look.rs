//! What others can do about a run: look on, and tell the worker something.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader};
use std::thread;

use ork_home::{at, replace};

use crate::{ADDITION, LOG, PAUSE, RunError, Runs, is_going_on};

/// Whoever has something to tell holds this, so that no text takes the place of another one.
const TURN: &str = "addition.lock";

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
    pub fn steer(&self, id: u32, text: &str) -> Result<(), RunError> {
        self.find(id)?;
        match self.tell(id, text) {
            Ok(true) => Ok(()),
            Ok(false) => Err(RunError::HasEnded(id)),
            Err(error) => Err(RunError::Tell(error)),
        }
    }

    /// Leaves a text for the worker until that one has taken it. False if the run ended before.
    fn tell(&self, id: u32, text: &str) -> io::Result<bool> {
        let directory = self.path(id);
        let turn = File::create(directory.join(TURN))?;
        turn.lock()?;
        let path = directory.join(ADDITION);
        replace(&path, text.as_bytes())?;
        while path.exists() {
            if !is_going_on(&directory) {
                // If it is gone now, the worker got it at the last moment.
                return Ok(fs::remove_file(&path).is_err());
            }
            thread::sleep(PAUSE);
        }
        Ok(true)
    }
}

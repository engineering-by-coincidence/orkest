//! The events of a run on disk, one JSON object on a line.
//!
//! The owner of the run and the gate write to the same file. Both only add to its end, and a line
//! goes in with one write, so neither tears a line of the other.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use crate::{EVENTS, Event, Job, Runs, What, is_going_on};

/// Opens the events of a run that begins.
pub(crate) fn create(directory: &Path) -> io::Result<File> {
    let path = directory.join(EVENTS);
    OpenOptions::new().append(true).create(true).open(path)
}

pub(crate) fn add(mut file: &File, event: &Event) -> io::Result<()> {
    let mut line = serde_json::to_vec(event)?;
    line.push(b'\n');
    file.write_all(&line)
}

impl Runs {
    /// Notes a step of a command that the worker of a run put into the gate, at a time in seconds
    /// since 1970. Once the run is over this does nothing.
    pub fn note_job(&self, id: u32, at: u64, job: Job) -> io::Result<()> {
        let directory = self.path(id);
        if !is_going_on(&directory) {
            return Ok(());
        }
        let file = OpenOptions::new()
            .append(true)
            .open(directory.join(EVENTS))?;
        let what = What::Job(job);
        add(&file, &Event { at, what })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::thread;

    use super::{add, create};
    use crate::{EVENTS, Event, What};

    #[test]
    fn those_who_write_at_the_same_time_tear_no_line() {
        let directory = std::env::temp_dir().join(format!("ork-events-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let write = |letter: &str| {
            let file = create(&directory).unwrap();
            for at in 0..500 {
                let what = What::Said(letter.repeat(300));
                add(&file, &Event { at, what }).unwrap();
            }
        };
        thread::scope(|scope| {
            for letter in ["a", "b", "c", "d"] {
                scope.spawn(move || write(letter));
            }
        });
        let text = fs::read_to_string(directory.join(EVENTS)).unwrap();
        let events = text.lines().map(serde_json::from_str::<Event>);
        assert_eq!(events.flatten().count(), 2000);
        assert_eq!(text.lines().count(), 2000);
        fs::remove_dir_all(directory).unwrap();
    }
}

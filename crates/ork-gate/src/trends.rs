//! Local gate outcomes. Only the explicit report reads the daily files.

mod report;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::FileExt;
use std::path::Path;

use ork_home::create_private;
use serde::{Deserialize, Serialize};

use crate::{Exclusion, Gate, Policy};

pub use report::Report;

const DAY: u64 = 86_400;
const KEEP: u64 = 90;

#[derive(Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub(super) enum Event {
    Completed(Completion),
    Interrupted { count: usize },
}

/// Separate from the short diagnostic history. No hardware sample, paths, ids or arguments.
#[derive(Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Keep independent outcome flags in the daily record"
)]
pub(super) struct Completion {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclusion: Option<Exclusion>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub wait_by_reason_ms: BTreeMap<String, u64>,
    pub finished_ms: u64,
    pub policy: Policy,
    pub wait_ms: u64,
    pub run_ms: u64,
    pub success: bool,
    pub joined: bool,
    #[serde(default)]
    pub same_harness: bool,
    #[serde(default)]
    pub waited_behind: bool,
    pub reason: Option<String>,
}

impl Completion {
    fn start(&self) -> u64 {
        self.finished_ms.saturating_sub(self.run_ms)
    }
}

fn day_file(path: &Path) -> Option<u64> {
    let name = path.file_name()?.to_str()?;
    let number = name.strip_suffix(".jsonl")?.parse::<u64>().ok()?;
    (name == format!("{number}.jsonl")).then_some(number)
}

fn prune(dir: &Path, day: u64) -> io::Result<()> {
    for entry in fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        if day_file(&path).is_some_and(|n| day.saturating_sub(n) >= KEEP) {
            let _ = fs::remove_file(path);
        }
    }
    Ok(())
}

#[derive(Default)]
struct Journal {
    runs: Vec<Completion>,
    lost: Vec<(u64, usize)>,
    unreadable: usize,
}

impl Journal {
    fn include(&mut self, day: u64, file: File) -> io::Result<()> {
        for line in BufReader::new(file).split(b'\n') {
            let line = line?;
            match serde_json::from_slice(&line) {
                Ok(Event::Completed(run)) if run.finished_ms / 1000 / DAY == day => {
                    self.runs.push(run);
                }
                Ok(Event::Interrupted { count }) => self.lost.push((day, count)),
                _ => self.unreadable += 1,
            }
        }
        Ok(())
    }
}

impl Gate {
    /// The history lock serializes both slots. A damaged line cannot hide the next run.
    pub(super) fn append(&self, now: u64, event: &Event) -> io::Result<()> {
        let dir = self.directory.join("trends");
        create_private(&dir)?;
        let day = now / DAY;
        let path = dir.join(format!("{day}.jsonl"));
        if !path.try_exists()? {
            prune(&dir, day)?;
        }
        let mut file = File::options()
            .read(true)
            .create(true)
            .append(true)
            .open(path)?;
        let mut record = Vec::new();
        let mut last = [0];
        if let Some(offset) = file.metadata()?.len().checked_sub(1) {
            file.read_exact_at(&mut last, offset)?;
            if last != *b"\n" {
                record.push(b'\n');
            }
        }
        serde_json::to_writer(&mut record, event)?;
        record.push(b'\n');
        file.write_all(&record)
    }

    pub fn stats(&self, now: u64) -> io::Result<Report> {
        let today = now / DAY;
        let mut journal = Journal::default();
        for day in today.saturating_sub(KEEP - 1)..=today {
            let path = self.directory.join("trends").join(format!("{day}.jsonl"));
            match File::open(path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                result => journal.include(day, result?)?,
            }
        }
        Ok(Report::new(
            today, journal.runs, &journal.lost, journal.unreadable,
        ))
    }
}

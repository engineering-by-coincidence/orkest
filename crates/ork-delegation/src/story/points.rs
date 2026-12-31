//! What a worker has reached, by its own words and by what the gate saw.

use super::speech::Speech;
use super::{Job, Mark, Point};

/// How many points an overview has, apart from older commands that fail.
const MOST: usize = 6;

#[derive(Debug, Default)]
pub(super) struct Points {
    /// What the worker calls done, and the commands in the gate.
    firm: Kept,
    /// How the worker began each message, as long as it has marked nothing. Then that says better
    /// what is done, and these are gone.
    openings: Kept,
    /// How its last message begins, which is not a point yet because it is shown as a whole.
    last_opening: Option<Entry>,
    has_markers: bool,
    /// How many points there were, which puts those of both lists in one order.
    order: usize,
}

#[derive(Clone, Debug)]
struct Entry {
    order: usize,
    /// Which command this is the result of.
    check: Option<u64>,
    point: Point,
}

/// The newest points, and older commands that fail.
#[derive(Debug, Default)]
struct Kept {
    points: Vec<Entry>,
    /// How many there are with those that were dropped.
    count: usize,
}

impl Kept {
    fn push(&mut self, entry: Entry) {
        self.points.push(entry);
        self.count += 1;
        // A result can take the place of two older ones, so twice as many as necessary stay.
        keep_newest(&mut self.points, 2 * MOST);
    }

    /// Drops the results of a command. True if one of them was a failure.
    fn remove(&mut self, check: u64, is_outdated: impl Fn(Mark) -> bool) -> bool {
        let mut has_failed = false;
        let before = self.points.len();
        self.points.retain(|entry| {
            let mark = entry.point.mark;
            let goes = entry.check == Some(check) && is_outdated(mark);
            has_failed |= goes && mark == Mark::Failed;
            !goes
        });
        self.count -= before - self.points.len();
        has_failed
    }
}

impl Points {
    /// The newest one, unless that is only how the worker began a message.
    pub(super) fn newest(&self) -> Option<&Point> {
        self.firm.points.last().map(|entry| &entry.point)
    }

    pub(super) fn hear(&mut self, at: u64, speech: &Speech) {
        if speech.has_markers() {
            self.has_markers = true;
            self.openings = Kept::default();
            self.last_opening = None;
        }
        for text in speech.done.iter().flatten() {
            self.add(at, Mark::Reported, text, None);
        }
        if self.has_markers {
            return;
        }
        if let Some(text) = &speech.opening {
            if let Some(entry) = self.last_opening.take() {
                self.openings.push(entry);
            }
            self.last_opening = Some(self.entry(at, Mark::Reported, text, None));
        }
    }

    /// This settles what the gate saw of the same command before. True if it had failed.
    pub(super) fn passed(&mut self, at: u64, job: &Job) -> bool {
        let had_failed = self.firm.remove(job.check, |_| true);
        self.add(at, Mark::Passed, &job.command, Some(job.check));
        had_failed
    }

    pub(super) fn failed(&mut self, at: u64, job: &Job) {
        self.firm.remove(job.check, |mark| mark == Mark::Failed);
        self.add(at, Mark::Failed, &job.command, Some(job.check));
    }

    /// The points of an overview, the oldest first, and how many older ones there are.
    pub(super) fn shown(&self) -> (Vec<Point>, usize) {
        let mut points = self.firm.points.clone();
        points.extend(self.openings.points.iter().cloned());
        points.sort_by_key(|entry| entry.order);
        keep_newest(&mut points, MOST);
        let earlier = (self.firm.count + self.openings.count).saturating_sub(points.len());
        (
            points.into_iter().map(|entry| entry.point).collect(),
            earlier,
        )
    }

    fn add(&mut self, at: u64, mark: Mark, text: &str, check: Option<u64>) {
        let entry = self.entry(at, mark, text, check);
        self.firm.push(entry);
    }

    fn entry(&mut self, at: u64, mark: Mark, text: &str, check: Option<u64>) -> Entry {
        self.order += 1;
        let text = text.to_owned();
        Entry {
            order: self.order,
            check,
            point: Point { at, mark, text },
        }
    }
}

/// Drops all but the newest points. A command that fails stays, however old that is.
fn keep_newest(points: &mut Vec<Entry>, most: usize) {
    let mut excess = points.len().saturating_sub(most);
    points.retain(|Entry { point, .. }| {
        let is_old = excess > 0;
        excess = excess.saturating_sub(1);
        !is_old || point.mark == Mark::Failed
    });
}

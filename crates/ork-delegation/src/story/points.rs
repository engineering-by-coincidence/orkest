//! What a worker has reached, by its own words and by what the gate saw.

use super::speech::Speech;
use super::{Mark, Point};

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
    last_opening: Option<(usize, Point)>,
    has_markers: bool,
    /// How many points there were, which puts those of both lists in one order.
    order: usize,
}

/// The newest points, and older commands that fail.
#[derive(Debug, Default)]
struct Kept {
    points: Vec<(usize, Point)>,
    /// How many there are with those that were dropped.
    count: usize,
}

impl Kept {
    fn push(&mut self, order: usize, point: Point) {
        self.points.push((order, point));
        self.count += 1;
        // A result can take the place of two older ones, so twice as many as necessary stay.
        keep_newest(&mut self.points, 2 * MOST);
    }

    fn remove(&mut self, is_outdated: impl Fn(&Point) -> bool) {
        let before = self.points.len();
        self.points.retain(|(_, point)| !is_outdated(point));
        self.count -= before - self.points.len();
    }
}

impl Points {
    pub(super) fn hear(&mut self, at: u64, speech: &Speech) {
        if speech.has_markers() {
            self.has_markers = true;
            self.openings = Kept::default();
            self.last_opening = None;
        }
        for text in speech.done.iter().flatten() {
            self.add(at, Mark::Reported, text);
        }
        if self.has_markers {
            return;
        }
        if let Some(text) = &speech.opening {
            if let Some((order, point)) = self.last_opening.take() {
                self.openings.push(order, point);
            }
            let order = self.next();
            self.last_opening = Some((order, point(at, Mark::Reported, text)));
        }
    }

    /// This settles what the gate saw of the same command before.
    pub(super) fn passed(&mut self, at: u64, command: &str) {
        self.firm
            .remove(|it| it.mark != Mark::Reported && it.text == command);
        self.add(at, Mark::Passed, command);
    }

    pub(super) fn failed(&mut self, at: u64, command: &str) {
        self.firm
            .remove(|it| it.mark == Mark::Failed && it.text == command);
        self.add(at, Mark::Failed, command);
    }

    /// The points of an overview, the oldest first, and how many older ones there are.
    pub(super) fn shown(&self) -> (Vec<Point>, usize) {
        let mut points = self.firm.points.clone();
        points.extend(self.openings.points.iter().cloned());
        points.sort_by_key(|(order, _)| *order);
        keep_newest(&mut points, MOST);
        let earlier = (self.firm.count + self.openings.count).saturating_sub(points.len());
        (
            points.into_iter().map(|(_, point)| point).collect(),
            earlier,
        )
    }

    fn add(&mut self, at: u64, mark: Mark, text: &str) {
        let order = self.next();
        self.firm.push(order, point(at, mark, text));
    }

    fn next(&mut self) -> usize {
        self.order += 1;
        self.order
    }
}

fn point(at: u64, mark: Mark, text: &str) -> Point {
    let text = text.to_owned();
    Point { at, mark, text }
}

/// Drops all but the newest points. A command that fails stays, however old that is.
fn keep_newest(points: &mut Vec<(usize, Point)>, most: usize) {
    let mut excess = points.len().saturating_sub(most);
    points.retain(|(_, point)| {
        let is_old = excess > 0;
        excess = excess.saturating_sub(1);
        !is_old || point.mark == Mark::Failed
    });
}

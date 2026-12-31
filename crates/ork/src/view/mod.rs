//! The pages about a run, for someone who looks in. Everything here takes values and returns lines;
//! the output module draws them.

mod activity;
mod badge;
mod frame;
mod keys;
mod overview;
mod text;

#[cfg(test)]
mod tests;

use std::path::Path;

use ork_delegation::{Live, Overview, Seen, Standing, State, Story, What};

pub(crate) use self::badge::Badge;
pub(crate) use self::keys::{Key, Keys, Scroll};
pub(crate) use self::text::Line;

use self::overview::Facts;
use self::text::Tone;
use crate::age::span;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Page {
    #[default]
    Overview,
    Activity,
    Raw,
}

impl Page {
    const ALL: [Self; 3] = [Self::Overview, Self::Activity, Self::Raw];

    fn name(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Activity => "Activity",
            Self::Raw => "Raw output",
        }
    }

    /// True for a page that grows at its end, where the news is.
    fn follows(self) -> bool {
        self != Self::Overview
    }

    fn next(self) -> Self {
        match self {
            Self::Overview => Self::Activity,
            Self::Activity => Self::Raw,
            Self::Raw => Self::Overview,
        }
    }
}

/// The lines of a page for one width, and which of them are on the screen.
#[derive(Default)]
struct Pane {
    width: usize,
    lines: Vec<Line>,
    /// Where each entry begins, so that another width keeps the place of the reader.
    starts: Vec<usize>,
    /// The first line on the screen. None while the page stays where it opens.
    top: Option<usize>,
}

impl Pane {
    fn add(&mut self, entry: Vec<Line>) {
        self.starts.push(self.lines.len());
        self.lines.extend(entry);
    }

    /// Begins again with other lines for the same entries.
    fn fill(&mut self, width: usize, entries: impl Iterator<Item = Vec<Line>>) {
        let place = self.top.map(|top| {
            let entry = self.starts.partition_point(|it| *it <= top);
            let entry = entry.saturating_sub(1);
            let start = self.starts.get(entry).copied().unwrap_or_default();
            (entry, top.saturating_sub(start))
        });
        (self.width, self.lines, self.starts) = (width, Vec::new(), Vec::new());
        entries.for_each(|entry| self.add(entry));
        self.top = place.map(|(entry, offset)| {
            let start = self.starts.get(entry).copied();
            start.unwrap_or_default() + offset
        });
    }

    fn first(&self, page: Page, room: usize) -> usize {
        let last = self.lines.len().saturating_sub(room);
        let usual = if page.follows() { last } else { 0 };
        self.top.map_or(usual, |top| top.min(last))
    }

    fn scroll(&mut self, by: Scroll, page: Page, room: usize) {
        let last = self.lines.len().saturating_sub(room);
        let first = self.first(page, room);
        // One line of the page before stays in sight.
        let screen = room.saturating_sub(1).max(1);
        let top = match by {
            Scroll::Up => first.saturating_sub(1),
            Scroll::Down => first + 1,
            Scroll::PageUp => first.saturating_sub(screen),
            Scroll::PageDown => first + screen,
            Scroll::Start => 0,
            Scroll::End => last,
        };
        // Whoever comes back to the end sees the news again.
        self.top = (!page.follows() || top < last).then_some(top.min(last));
    }
}

/// What is known about a run, and what someone looks at.
pub(crate) struct View {
    topic: String,
    /// Where the worker works, with a slash at the end. Its paths are short without it.
    directory: String,
    started: u64,
    standing: Standing,
    /// How long it took, once it has ended and somebody wrote that down.
    seconds: Option<u64>,
    story: Story,
    live: Vec<Live>,
    about: Overview,
    log: activity::Log,
    page: Page,
    overview: Pane,
    activity: Pane,
    raw: Pane,
    /// False when there is news that the page with the activity does not have.
    is_fresh: bool,
    size: (usize, usize),
    /// When the screen was drawn last.
    now: u64,
}

impl View {
    pub(crate) fn new(
        topic: String,
        started: u64,
        standing: Standing,
        seconds: Option<u64>,
    ) -> Self {
        let story = Story::default();
        let about = story.overview(&standing, started, &[]);
        Self {
            topic,
            directory: String::new(),
            started,
            standing,
            seconds,
            story,
            live: Vec::new(),
            about,
            log: activity::Log::default(),
            page: Page::default(),
            overview: Pane::default(),
            activity: Pane::default(),
            raw: Pane::default(),
            is_fresh: false,
            size: (0, 0),
            now: started,
        }
    }

    pub(crate) fn within(mut self, directory: &Path) -> Self {
        self.directory = format!("{}/", directory.display());
        self
    }

    /// Takes in what is new, and what the gate says now if that is known.
    pub(crate) fn hear(&mut self, seen: Seen, live: Option<Vec<Live>>) {
        self.log.add(&seen.log);
        let live = live.filter(|live| *live != self.live);
        if seen.events.is_empty() && live.is_none() {
            return;
        }
        self.live = live.unwrap_or_else(|| std::mem::take(&mut self.live));
        for mut event in seen.events {
            if let What::Did(call) = &mut event.what {
                *call = activity::plain(call, &self.directory);
            }
            self.story.add(event);
        }
        let (started, live) = (self.started, &self.live);
        self.about = self.story.overview(&self.standing, started, live);
        // A worker can be silent for long before its time is up.
        let end = self.seconds.map(|seconds| started + seconds);
        self.about.since = self.about.since.max(end.unwrap_or_default());
        self.is_fresh = false;
    }

    /// Goes to another page or another place on this one.
    pub(crate) fn press(&mut self, key: Key) {
        match key {
            Key::Open(page) => self.page = page,
            Key::Next => self.page = self.page.next(),
            // There are three of them.
            Key::Previous => self.page = self.page.next().next(),
            Key::Scroll(by) => {
                // This page may not have been on the screen yet.
                self.fill(self.size.0, self.now);
                let (page, room) = (self.page, frame::room(self.size.1));
                self.pane().scroll(by, page, room);
            }
            Key::Close | Key::Interrupt => {}
        }
    }

    /// The whole screen for a terminal of this size, at a time in seconds since 1970.
    pub(crate) fn screen(&mut self, size: (usize, usize), now: u64) -> Vec<Line> {
        let (width, height) = size;
        (self.size, self.now) = (size, now);
        self.fill(width, now);
        let time = match (&self.standing, self.seconds) {
            (_, Some(seconds)) => span(seconds),
            (Standing::GoesOn, None) => span(now.saturating_sub(self.started)),
            // Nobody knows when it stopped.
            (_, None) => String::new(),
        };
        let mark = match self.about.state {
            State::Working | State::Queued { .. } | State::Checking { .. } => (Tone::Strong, "◉"),
            State::Answered => (Tone::Strong, "●"),
            State::Failed(_) | State::Stopped => (Tone::Bad, "✗"),
        };
        let task = frame::task(mark, &self.topic, &time, width);
        let current = self.page;
        let pane = self.pane();
        let first = pane.first(current, frame::room(height));
        frame::screen(task, current, &pane.lines, first, size)
    }

    fn pane(&mut self) -> &mut Pane {
        match self.page {
            Page::Overview => &mut self.overview,
            Page::Activity => &mut self.activity,
            Page::Raw => &mut self.raw,
        }
    }

    /// Brings the page that is shown up to date. A log only grows, so its lines are kept.
    fn fill(&mut self, width: usize, now: u64) {
        let (rows, started) = (self.story.rows(), self.started);
        match self.page {
            Page::Overview => {
                let facts = Facts {
                    overview: &self.about,
                    rows,
                    started,
                    now,
                };
                let lines = overview::lines(facts, width);
                self.overview.fill(width, std::iter::once(lines));
            }
            Page::Activity if !self.is_fresh || self.activity.width != width => {
                let entries = rows.iter().map(|row| activity::full(row, started, width));
                self.activity.fill(width, entries);
                self.is_fresh = true;
            }
            Page::Activity => {}
            Page::Raw => {
                let known = self.raw.starts.len();
                let entry = |line| activity::raw(line, width);
                if self.raw.width == width {
                    let news = self.log.lines.iter().skip(known).map(entry);
                    news.for_each(|entry| self.raw.add(entry));
                } else {
                    self.raw.fill(width, self.log.lines.iter().map(entry));
                }
            }
        }
    }
}

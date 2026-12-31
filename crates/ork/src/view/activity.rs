//! What a worker does, one entry for each step, and the log as it is.

use ork_delegation::{Job, Row, Step, What};

use super::frame::{WITH_COLUMN, margin};
use super::text::{Line, Tone, chop, cut, width, wrap};
use crate::output::Thoughts;

/// Everything about one row, for the page with the activity.
pub(super) fn full(row: &Row, started: u64, width: usize) -> Vec<Line> {
    let margin = margin(width);
    let room = width.saturating_sub(2 * margin);
    let (first, start) = opening(row, started, room);
    let (text, end) = words(&row.what);
    let tone = mark(&row.what).1;
    let room = room.saturating_sub(start);
    let texts = match row.what {
        // Commands are long, and nobody reads them here. The raw output has all of each one.
        What::Did(_) | What::Job(_) => vec![shorten(&text, end, room)],
        _ => wrap(&text, room),
    };
    let mut line = Some(first);
    let mut add = |tone, text: &str| {
        let line = line.take().unwrap_or_default();
        line.at(start).with(tone, text).indented(margin)
    };
    let mut lines: Vec<Line> = texts.iter().map(|text| add(tone, text)).collect();
    if row.count > 1 {
        lines.push(add(Tone::Dim, &cut(&times(row, started), room)));
    }
    lines
}

/// One line about a row.
pub(super) fn brief(row: &Row, started: u64, room: usize) -> Line {
    let (line, start) = opening(row, started, room);
    let (text, end) = words(&row.what);
    let times = match row.count {
        0 | 1 => String::new(),
        _ if room >= WITH_COLUMN => format!("  {}", times(row, started)),
        count => format!(" {count}×"),
    };
    let text = shorten(&text, end, room.saturating_sub(start + width(&times)));
    let line = line.at(start).with(mark(&row.what).1, &text);
    line.with(Tone::Dim, &times)
}

/// The time of a row and its mark, and the column where its text begins.
fn opening(row: &Row, started: u64, room: usize) -> (Line, usize) {
    let time = clock(row.from, started);
    let start = width(&time) + if room >= WITH_COLUMN { 3 } else { 1 };
    let (mark, tone) = mark(&row.what);
    let line = Line::of(Tone::Dim, &time).at(start).with(tone, mark);
    (line, start + 2)
}

/// A text as far as it fits, with an end that is never cut off.
fn shorten(text: &str, end: &str, room: usize) -> String {
    cut(text, room.saturating_sub(width(end))) + end
}

/// A use of a tool without what is the same in all of them: the directory of the worker, and the shell
/// that Codex shows around each command.
pub(super) fn plain(call: &str, directory: &str) -> String {
    let call = match directory {
        "" | "/" => call.to_owned(),
        directory => within(call, directory),
    };
    let shell = [" /bin/zsh -lc ", " /bin/bash -lc ", " bash -lc "];
    let parts = shell.iter().find_map(|it| call.split_once(it));
    match parts {
        Some((tool @ "command_execution", script)) => {
            format!("{tool} {}", script.trim_matches(['\'', '"']))
        }
        _ => call,
    }
}

/// The text with its paths as seen from this directory, which has a slash at the end.
fn within(text: &str, directory: &str) -> String {
    let mut parts = text.split(directory);
    let mut short = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let is_name = |letter: char| letter.is_alphanumeric() || "-_./~".contains(letter);
        if short.ends_with(is_name) {
            // The end of a longer path.
            short.push_str(directory);
        } else if !part.starts_with(is_name) {
            short.push_str("./");
        }
        short.push_str(part);
    }
    short
}

/// What a row says without its time, and how that ended if it is a job.
pub(super) fn words(what: &What) -> (String, &'static str) {
    match what {
        What::Thought(text)
        | What::Said(text)
        | What::Did(text)
        | What::Failed(text)
        | What::Told(text) => (text.clone(), ""),
        What::Job(Job { command, step, .. }) => {
            let end = match step {
                Step::Queued => " waits",
                Step::Started => " runs",
                Step::Passed => " passed",
                Step::Failed => " failed",
                Step::Deferred => " did not run",
            };
            (command.clone(), end)
        }
    }
}

/// The signs of the log, and for what the worker says and for the gate those of the first page.
fn mark(what: &What) -> (&'static str, Tone) {
    match what {
        What::Said(_) => ("•", Tone::Plain),
        What::Thought(_) => ("", Tone::Dim),
        What::Did(_) => ("-", Tone::Dim),
        What::Failed(_) => ("!", Tone::Bad),
        What::Told(_) => (">", Tone::Strong),
        What::Job(job) => match job.step {
            Step::Passed => ("✓", Tone::Good),
            Step::Failed => ("✗", Tone::Bad),
            Step::Queued | Step::Started | Step::Deferred => ("○", Tone::Plain),
        },
    }
}

fn times(row: &Row, started: u64) -> String {
    format!(
        "{} times, last {}",
        row.count,
        clock(row.to, started).trim()
    )
}

/// The minutes and seconds since the start, as in the log.
fn clock(at: u64, started: u64) -> String {
    let seconds = at.saturating_sub(started);
    format!("{:>5}", format!("{}:{:02}", seconds / 60, seconds % 60))
}

/// The log of a run, line by line, with the thoughts apart.
#[derive(Default)]
pub(super) struct Log {
    pub(super) lines: Vec<(String, Option<String>)>,
    /// The start of a line whose end has not been written yet.
    part: String,
    thoughts: Thoughts,
}

impl Log {
    pub(super) fn add(&mut self, news: &str) {
        self.part.push_str(news);
        let Some((whole, rest)) = self.part.rsplit_once('\n') else {
            return;
        };
        for line in whole.split('\n') {
            let (plain, thought) = self.thoughts.split(line);
            let thought = thought.map(str::to_owned);
            self.lines.push((plain.to_owned(), thought));
        }
        self.part = rest.to_owned();
    }
}

/// A line of the log, broken where the terminal ends.
pub(super) fn raw((plain, thought): &(String, Option<String>), width: usize) -> Vec<Line> {
    let Some(thought) = thought else {
        let parts = chop(plain, width);
        return parts.iter().map(|it| Line::of(Tone::Plain, it)).collect();
    };
    let whole = chop(&format!("{plain}{thought}"), width);
    let parts = whole.iter().enumerate().map(|(number, part)| {
        let start = part.strip_prefix(plain.as_str()).filter(|_| number == 0);
        start.map_or_else(
            || Line::of(Tone::Dim, part),
            |thought| Line::of(Tone::Plain, plain).with(Tone::Dim, thought),
        )
    });
    parts.collect()
}

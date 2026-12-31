//! The first page: how a run stands, what its worker says, and what the gate has seen.

use std::iter;

use ork_delegation::{Job, Mark, Note, Overview, Point, Row, State, Step, What};

use super::activity;
use super::frame::{WIDEST, WITH_COLUMN, margin};
use super::text::{Line, Tone, cut, width, wrap, wrap_within};
use crate::age::{ago, span};

/// How many lines of the latest update are shown, and of the report at the end. The rest is on the page
/// with the activity.
const MOST_OF_UPDATE: usize = 6;
const MOST_OF_REPORT: usize = 12;

/// How many lines a thought, a point or a reason gets.
const MOST_OF_POINT: usize = 3;

/// How much of the activity is shown.
const RECENT: usize = 4;

/// After so many seconds without a sign of the worker, the page says so.
const QUIET: u64 = 5 * 60;

/// What the page is about, and when it is looked at.
#[derive(Clone, Copy)]
pub(super) struct Facts<'a> {
    pub(super) overview: &'a Overview,
    pub(super) rows: &'a [Row],
    pub(super) started: u64,
    pub(super) now: u64,
}

/// A text with a word at the right edge that says where it is from, or how old it is.
struct Item<'a> {
    /// What stands in front of it. The headings have no place for one.
    mark: Option<&'a str>,
    tone: Tone,
    text: &'a str,
    tag: &'a str,
}

pub(super) fn lines(facts: Facts<'_>, width: usize) -> Vec<Line> {
    let margin = margin(width);
    let room = width.min(WIDEST).saturating_sub(2 * margin);
    let sections = [
        facts.state(room),
        facts.update(room),
        facts.points(room),
        facts.recent(room),
    ];
    let mut lines: Vec<Line> = Vec::new();
    for section in sections.into_iter().filter(|it| !it.is_empty()) {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        lines.extend(section.into_iter().map(|line| line.indented(margin)));
    }
    lines
}

impl Facts<'_> {
    fn ago(self, at: u64) -> String {
        ago(self.now.saturating_sub(at))
    }

    fn is_over(self) -> bool {
        matches!(
            self.overview.state,
            State::Answered | State::Failed(_) | State::Stopped
        )
    }

    /// What the run and the gate have established. Nothing in here is the word of the worker, except
    /// where it says so.
    fn state(self, room: usize) -> Vec<Line> {
        let Overview { state, since, .. } = self.overview;
        let (words, tone) = match state {
            State::Working => ("WORKING", Tone::Strong),
            State::Queued { .. } => ("WAITING FOR VERIFICATION", Tone::Warning),
            State::Checking { .. } => ("VERIFYING", Tone::Strong),
            State::Answered => ("FINISHED", Tone::Strong),
            State::Failed(_) => ("FAILED", Tone::Bad),
            State::Stopped => ("STOPPED", Tone::Bad),
        };
        let time = if self.is_over() {
            self.ago(*since)
        } else if *since <= self.started {
            // The time of the whole run is right above.
            String::new()
        } else {
            span(self.now.saturating_sub(*since))
        };
        let heading = Item {
            mark: None,
            tone,
            text: words,
            tag: &time,
        };
        let mut lines = heading.lines(room);
        let mut say = |tone, text: &str| {
            let (text, _) = wrap_within(text, room, MOST_OF_POINT);
            lines.extend(text.iter().map(|it| Line::of(tone, it)));
        };
        if !self.is_over() && self.overview.blocker.is_some() {
            say(Tone::Warning, "Says it is blocked");
        }
        match state {
            State::Queued { command, reason } => {
                let reason = match reason.trim() {
                    "" => String::new(),
                    reason => format!(": {reason}"),
                };
                let text = format!("Not verified yet. {command} waits{reason}");
                say(Tone::Warning, &text);
            }
            State::Checking { command } => say(Tone::Plain, &format!("{command} runs")),
            State::Failed(reason) => say(Tone::Bad, reason),
            State::Stopped => say(Tone::Plain, "From outside, without an answer"),
            State::Working | State::Answered => {}
        }
        if !self.overview.unfinished.is_empty() {
            let commands = self.overview.unfinished.join(", ");
            let text = format!("Not verified. The gate saw no result of {commands}");
            say(Tone::Bad, &text);
        }
        if let Some(failed) = self.last_failed()
            && !matches!(state, State::Queued { .. })
        {
            let yet = if self.is_over() { "" } else { " yet" };
            let ago = self.ago(failed.at);
            let text = format!("Not verified{yet}. {} failed {ago}", failed.text);
            say(Tone::Bad, &text);
        }
        lines
    }

    /// The last command that the gate saw the end of, if that failed. An older failure stays among the
    /// points, but a wider check may have passed since.
    fn last_failed(&self) -> Option<&Point> {
        let mut points = self.overview.points.iter().rev();
        let last = points.find(|it| it.mark != Mark::Reported);
        last.filter(|it| it.mark == Mark::Failed)
    }

    /// What the worker said last and has thought since, or what is known in place of that.
    fn update(self, room: usize) -> Vec<Line> {
        let Overview {
            latest,
            thought,
            blocker,
            next,
            points,
            ..
        } = self.overview;
        if latest.is_none() && thought.is_none() {
            // What it has marked stands right below.
            let has_marked = points.iter().any(|it| it.mark == Mark::Reported);
            return if has_marked || blocker.is_some() || next.is_some() {
                self.quiet(room)
            } else {
                self.silence(room)
            };
        }
        let told = |note: &Note, verb: &str, most: usize, page: &str| {
            let text = note.text.lines().filter(|it| !it.trim().is_empty());
            let text: Vec<_> = text.collect();
            let (text, is_cut) = wrap_within(&text.join("\n"), room, most);
            let more = if is_cut { page } else { "" };
            let end = format!("{verb} {}{more}", self.ago(note.at));
            let text = text.iter().map(|it| Line::of(Tone::Plain, it));
            text.chain(iter::once(Line::of(Tone::Dim, &cut(&end, room))))
                .collect::<Vec<_>>()
        };
        let most = if self.is_over() {
            MOST_OF_REPORT
        } else {
            MOST_OF_UPDATE
        };
        let said = latest.as_ref();
        let said = said.map(|it| told(it, "said", most, ", more under Activity"));
        let thought = thought.as_ref();
        let thought = thought.map(|it| told(it, "thought", MOST_OF_POINT, ", more in Raw output"));
        let quiet = self.quiet(room);
        said.into_iter()
            .chain(thought)
            .flatten()
            .chain(quiet)
            .collect()
    }

    /// How long nothing has come from a worker that should work, if that is long.
    pub(super) fn quiet_for(self) -> Option<u64> {
        let Overview {
            state,
            latest,
            thought,
            ..
        } = self.overview;
        let words = [latest, thought].into_iter().flatten().map(|it| it.at);
        let last = words.chain(self.last_action().map(|it| it.to)).max()?;
        let time = self.now.saturating_sub(last);
        (*state == State::Working && time >= QUIET).then_some(time)
    }

    /// The same with what it did last. The age of its words stands beside them.
    fn quiet(self, room: usize) -> Vec<Line> {
        let (Some(time), Some(action)) = (self.quiet_for(), self.last_action()) else {
            return Vec::new();
        };
        let (what, end) = activity::words(&action.what);
        let what = cut(&what, 2 * room);
        let text = format!("Nothing new for {}. Last action: {what}{end}", span(time));
        let (text, _) = wrap_within(&text, room, MOST_OF_POINT);
        text.iter().map(|it| Line::of(Tone::Warning, it)).collect()
    }

    /// What came from the worker last, apart from its thoughts. That can be one more of an earlier row.
    fn last_action(&self) -> Option<&Row> {
        let rows = self.rows.iter();
        rows.filter(|it| !matches!(it.what, What::Told(_) | What::Thought(_)))
            .max_by_key(|it| it.to)
    }

    fn silence(self, room: usize) -> Vec<Line> {
        let nothing = if self.is_over() {
            "No update"
        } else {
            "No update yet"
        };
        let text = self.last_action().map_or_else(
            || format!("{nothing}."),
            |row| {
                let (what, end) = activity::words(&row.what);
                let (ago, what) = (self.ago(row.to), cut(&what, 2 * room));
                format!("{nothing}. Last action {ago}: {what}{end}")
            },
        );
        let (text, _) = wrap_within(&text, room, MOST_OF_POINT);
        text.iter().map(|it| Line::of(Tone::Plain, it)).collect()
    }

    fn points(self, room: usize) -> Vec<Line> {
        let Overview {
            latest,
            blocker,
            trouble,
            next,
            points,
            earlier,
            ..
        } = self.overview;
        // A message of markers alone stands above as it is.
        let is_above = |at, text: &str| {
            let latest = latest.as_ref();
            latest.is_some_and(|it| it.at == at && it.text.contains(text))
        };
        let mut lines = Vec::new();
        let mut add = |mark, tone, text: &str, tag: &str| {
            let item = Item {
                mark: Some(mark),
                tone,
                text,
                tag,
            };
            lines.extend(item.lines(room));
        };
        if let Some(Note { at, text }) = trouble {
            let tag = format!("tool failed {}", self.ago(*at));
            add("!", Tone::Bad, text, &tag);
        }
        if let Some(Note { at, text }) = blocker {
            let text = format!("Blocked: {text}");
            add(
                "⚠",
                Tone::Warning,
                &text,
                &format!("said {}", self.ago(*at)),
            );
        }
        if *earlier > 0 {
            add("", Tone::Dim, &format!("{earlier} earlier ones"), "");
        }
        for Point { at, mark, text } in points {
            match mark {
                Mark::Reported if is_above(*at, text) => {}
                Mark::Reported => add("•", Tone::Plain, text, "reported"),
                Mark::Passed => add("✓", Tone::Good, text, "passed"),
                Mark::Failed => add("✗", Tone::Bad, text, "failed"),
            }
        }
        if let Some(Note { at, text }) = next
            && !is_above(*at, text)
        {
            add("→", Tone::Plain, &format!("Next: {text}"), "reported");
        }
        lines
    }

    fn recent(self, room: usize) -> Vec<Line> {
        if self.rows.is_empty() {
            return Vec::new();
        }
        let title = "── Recent activity ";
        let rule = "─".repeat(room.saturating_sub(width(title)));
        let heading = Line::of(Tone::Dim, &cut(&format!("{title}{rule}"), room));
        let mut lines = vec![heading, Line::default()];
        let rows = self.rows.iter().enumerate().rev();
        let rows = rows.filter(|(place, row)| !self.is_outdated(*place, row));
        let mut rows: Vec<_> = rows.take(RECENT).collect();
        rows.reverse();
        let rows = rows.into_iter();
        lines.extend(rows.map(|(_, row)| activity::brief(row, self.started, room)));
        let folded: usize = self.rows.iter().map(|it| it.count.saturating_sub(1)).sum();
        if folded > 0 {
            let checks = if folded == 1 { "check" } else { "checks" };
            let text = format!("{folded} repeated {checks} folded");
            lines.push(Line::default());
            lines.extend(wrap(&text, room).iter().map(|it| Line::of(Tone::Dim, it)));
        }
        lines
    }

    /// True for a command that waits or runs, if it has come further since.
    fn is_outdated(&self, place: usize, row: &Row) -> bool {
        let What::Job(Job { pid, step, .. }) = &row.what else {
            return false;
        };
        let mut later = self.rows.iter().skip(place + 1);
        matches!(step, Step::Queued | Step::Started)
            && later.any(|it| matches!(&it.what, What::Job(job) if job.pid == *pid))
    }
}

impl Item<'_> {
    /// A long text goes on below. The tag stays at the right edge: beside the first line where there
    /// is room for a column, or else after the text.
    fn lines(&self, room: usize) -> Vec<Line> {
        let gap = if room >= WITH_COLUMN { 3 } else { 2 };
        let start = self.mark.map_or(0, |_| gap);
        let room_beside = room.saturating_sub(start + width(self.tag) + 2);
        let has_column = room >= WITH_COLUMN || width(self.text) <= room_beside;
        let room_for_text = if has_column {
            room_beside
        } else {
            room.saturating_sub(start)
        };
        let (text, _) = wrap_within(self.text, room_for_text, MOST_OF_POINT);
        let mut lines: Vec<Line> = text
            .iter()
            .enumerate()
            .map(|(number, text)| {
                let mark = self.mark.filter(|_| number == 0).unwrap_or_default();
                Line::of(self.tone, mark).at(start).with(self.tone, text)
            })
            .collect();
        if self.tag.is_empty() {
            return lines;
        }
        let place = if has_column {
            lines.first_mut()
        } else {
            lines.last_mut()
        };
        let edge = room.saturating_sub(width(self.tag));
        let tag = |line: Line| line.at(edge).with(Tone::Dim, self.tag);
        match place {
            Some(line) if line.width() < edge => *line = tag(std::mem::take(line)),
            _ => lines.push(tag(Line::default())),
        }
        lines
    }
}

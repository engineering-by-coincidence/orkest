//! What is around the pages: the task above them, and below them how to go on.

use super::Page;
use super::text::{Line, Tone, cut, width as columns};

/// From this height on, there is an empty line below the task.
const WITH_AIR: usize = 12;

/// Longer lines are hard to read. Only the raw output and long texts of the activity are as wide as
/// the terminal.
pub(super) const WIDEST: usize = 90;

/// From this width on, what stands at the right edge has a column of its own.
pub(super) const WITH_COLUMN: usize = 46;

/// The space at both sides of a page.
pub(super) fn margin(width: usize) -> usize {
    usize::from(width >= 32)
}

/// How many lines of a page fit in between.
pub(super) fn room(height: usize) -> usize {
    height.saturating_sub(above(height) + 2)
}

fn above(height: usize) -> usize {
    if height >= WITH_AIR { 2 } else { 1 }
}

/// A whole screen: the lines of a page from `first` on, and everything around them.
pub(super) fn screen(
    task: Line,
    page: Page,
    lines: &[Line],
    first: usize,
    (width, height): (usize, usize),
) -> Vec<Line> {
    let room = room(height);
    let mut screen = vec![task];
    screen.resize(above(height), Line::default());
    screen.extend(lines.iter().skip(first).take(room).cloned());
    screen.resize(above(height) + room, Line::default());
    screen.push(below(lines.len().saturating_sub(first + room), page, width));
    screen.push(pages(page, width));
    screen.truncate(height);
    // A terminal can be narrower than the words that stay whole.
    screen.into_iter().map(|line| line.clipped(width)).collect()
}

/// The task, and at the right edge how long it has taken.
pub(super) fn task(mark: (Tone, &str), topic: &str, time: &str, width: usize) -> Line {
    let margin = margin(width);
    let room = width.min(WIDEST).saturating_sub(2 * margin);
    let start = if margin > 0 { 3 } else { 2 };
    let edge = room.saturating_sub(columns(time));
    let topic = cut(topic, edge.saturating_sub(start + 2));
    let line = Line::of(mark.0, mark.1)
        .at(start)
        .with(Tone::Strong, &topic);
    line.at(edge).with(Tone::Plain, time).indented(margin)
}

fn below(count: usize, page: Page, width: usize) -> Line {
    let lines = match count {
        0 => return Line::default(),
        1 => "1 more line".to_owned(),
        _ => format!("{count} more lines"),
    };
    let newest = if page.follows() {
        ", G for the newest"
    } else {
        ""
    };
    let margin = margin(width);
    let text = cut(
        &format!("↓ {lines}{newest}"),
        width.saturating_sub(2 * margin),
    );
    Line::of(Tone::Warning, &text).indented(margin)
}

/// All pages with the current one marked, and the keys, as far as there is room for the names.
fn pages(current: Page, width: usize) -> Line {
    let margin = margin(width);
    let room = width.min(WIDEST).saturating_sub(2 * margin);
    let choices = [
        (Names::Apart, "↑↓ scroll   q close"),
        (Names::Apart, "q close"),
        (Names::Close, "q close"),
        (Names::Close, "q"),
        (Names::Current, "q close"),
        (Names::Current, "q"),
    ];
    let line = choices.into_iter().find_map(|(names, keys)| {
        let line = names.line(current);
        let start = room.checked_sub(columns(keys))?;
        (line.width() < start).then(|| line.at(start).with(Tone::Dim, keys))
    });
    let line = line.unwrap_or_else(|| Names::Current.line(current));
    line.indented(margin)
}

/// How much of the names of the pages is shown.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Names {
    Apart,
    Close,
    /// Of the others only the number.
    Current,
}

impl Names {
    fn line(self, current: Page) -> Line {
        let mut line = Line::default();
        for (number, page) in (1..).zip(Page::ALL) {
            let name = page.name();
            let (tone, text) = match self {
                _ if page == current => (Tone::Strong, format!("[{number} {name}]")),
                Self::Apart => (Tone::Plain, format!(" {number} {name} ")),
                Self::Close => (Tone::Plain, format!("{number} {name}")),
                Self::Current => (Tone::Plain, number.to_string()),
            };
            let gap = if number > 1 { " " } else { "" };
            line = line.with(Tone::Plain, gap).with(tone, &text);
        }
        line
    }
}

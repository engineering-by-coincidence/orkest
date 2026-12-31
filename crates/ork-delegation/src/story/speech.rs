//! What a worker says, taken apart: what it marks as done, blocked or next, and the rest.

use std::iter::Peekable;

/// The most letters of a text in an overview.
const LONGEST: usize = 400;

/// About how many bytes of a message an overview has. No page shows as many of them.
const ENOUGH: usize = 2000;

/// The marks of a list item.
const BULLETS: [&str; 4] = ["- ", "* ", "+ ", "• "];

/// One message. A list is missing if the worker wrote nothing behind that marker, and empty if it wrote
/// that there is nothing, as in "Blocked: none".
#[derive(Debug, Default)]
pub(super) struct Speech {
    pub(super) done: Option<Vec<String>>,
    pub(super) blocked: Option<Vec<String>>,
    pub(super) next: Option<Vec<String>>,
    /// All but what belongs to a marker, with a line for each paragraph and each item of a list.
    pub(super) text: Option<String>,
    /// The first sentence of that.
    pub(super) opening: Option<String>,
}

#[derive(Clone, Copy)]
enum Marker {
    Done,
    Blocked,
    Next,
}

impl Speech {
    pub(super) fn read(message: &str) -> Self {
        let mut speech = Self::default();
        let mut others = Vec::new();
        let mut lines = message.lines().map(str::trim).peekable();
        while let Some(line) = lines.next() {
            match marked(line) {
                Some((marker, "")) => {
                    speech.mark_below(marker, &mut lines);
                    others.push("");
                }
                Some((marker, text)) => speech.mark(marker, text),
                None => others.push(line),
            }
        }
        let paragraphs = others.split(|line| line.is_empty() || line.starts_with('#'));
        let parts = paragraphs.flat_map(|lines| lines.chunk_by(|_, next| item(next).is_none()));
        for part in parts.map(|lines| lines.join(" ")) {
            match &mut speech.text {
                None => {
                    speech.opening = Some(cut(sentence(item(&part).unwrap_or(&part))));
                    speech.text = Some(cut(&part));
                }
                Some(text) if text.len() < ENOUGH => {
                    text.push('\n');
                    text.push_str(&cut(&part));
                }
                Some(_) => break,
            }
        }
        speech
    }

    /// Takes what stands below a marker that has nothing behind it: a list, or else a paragraph.
    fn mark_below<'a>(
        &mut self,
        marker: Marker,
        lines: &mut Peekable<impl Iterator<Item = &'a str>>,
    ) {
        while lines.next_if(|line| line.is_empty()).is_some() {}
        let mut paragraph = Vec::new();
        while let Some(line) = lines.next_if(|line| is_plain(line)) {
            paragraph.push(line);
        }
        if !paragraph.is_empty() {
            self.mark(marker, &paragraph.join(" "));
            return;
        }
        let is_in_list = |line: &&str| line.is_empty() || item(line).is_some();
        while let Some(line) = lines.next_if(|line| is_in_list(line) && marked(line).is_none()) {
            if let Some(item) = item(line) {
                self.mark(marker, item);
            }
        }
    }

    /// What it marks as done and next, for a message that says nothing else. What blocks the worker
    /// has a place of its own.
    pub(super) fn marks(&self) -> Option<String> {
        let marks = [("Done", &self.done), ("Next", &self.next)];
        let lines = marks.into_iter().filter_map(|(name, texts)| {
            let texts = texts.as_ref().filter(|texts| !texts.is_empty())?;
            Some(format!("{name}: {}", texts.join("; ")))
        });
        let lines = lines.collect::<Vec<_>>().join("\n");
        (!lines.is_empty()).then_some(lines)
    }

    pub(super) fn has_markers(&self) -> bool {
        self.done.is_some() || self.blocked.is_some() || self.next.is_some()
    }

    fn mark(&mut self, marker: Marker, text: &str) {
        let texts = match marker {
            Marker::Done => &mut self.done,
            Marker::Blocked => &mut self.blocked,
            Marker::Next => &mut self.next,
        };
        let texts = texts.get_or_insert_default();
        if !is_nothing(text) {
            texts.push(cut(text));
        }
    }
}

/// The marker that a line begins with, and what stands behind it. There can be a list dash or the
/// sign for bold letters around it.
fn marked(line: &str) -> Option<(Marker, &str)> {
    let (word, text) = line.split_once(':')?;
    let word = item(word).unwrap_or(word);
    let word = word.trim_matches(['#', '*', '_', ' ']);
    let markers = [
        ("done", Marker::Done),
        ("blocked", Marker::Blocked),
        ("next", Marker::Next),
    ];
    let (_, marker) = markers
        .into_iter()
        .find(|(name, _)| word.eq_ignore_ascii_case(name))?;
    let text = text.strip_prefix("__").unwrap_or(text);
    let text = text.trim_start_matches('*').trim();
    // The end of bold letters that began before the marker.
    let is_open = text.matches("**").count() % 2 == 1;
    let text = text.strip_suffix("**").filter(|_| is_open).unwrap_or(text);
    Some((marker, text))
}

/// True for a line of a paragraph.
fn is_plain(line: &str) -> bool {
    let is_other = line.is_empty() || line.starts_with('#');
    !is_other && item(line).is_none() && marked(line).is_none()
}

/// The text of a list item.
fn item(line: &str) -> Option<&str> {
    let bullet = BULLETS.iter().find_map(|bullet| line.strip_prefix(bullet));
    let number = || {
        let text = line.trim_start_matches(|letter: char| letter.is_ascii_digit());
        let has_number = text.len() < line.len();
        let text = text.strip_prefix(". ").or_else(|| text.strip_prefix(") "));
        text.filter(|_| has_number)
    };
    bullet.or_else(number).map(str::trim_start)
}

/// True for "none" and the like. "Nothing works" is something else.
fn is_nothing(text: &str) -> bool {
    let text = text.replace(['*', '_'], "").to_lowercase();
    let text = text.trim_matches(['.', ' ']);
    let times = [
        "at the moment", "at present", "right now", "for now", "so far", "currently", "yet",
    ];
    let mut before = times.iter().filter_map(|time| text.strip_suffix(time));
    let text = before.next().map_or(text, str::trim_end);
    let words = [
        "n/a", "no", "none", "nothing", "no blocker", "no blockers", "not blocked",
    ];
    words.contains(&text)
}

/// The first sentence. A dot in front of a small letter is part of an abbreviation.
fn sentence(paragraph: &str) -> &str {
    let is_end = |space: &usize| {
        let (sentence, rest) = paragraph.split_at(*space);
        let is_small = rest.trim_start().starts_with(char::is_lowercase);
        sentence.ends_with(['.', '!', '?']) && !is_small
    };
    let mut spaces = paragraph.match_indices(' ').map(|(index, _)| index);
    let end = spaces.find(is_end).unwrap_or(paragraph.len());
    paragraph.split_at(end).0
}

/// A text on one line, which ends with a whole word if it is too long.
pub(super) fn cut(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    let line = words.join(" ");
    let Some((end, letter)) = line.char_indices().nth(LONGEST) else {
        return line;
    };
    let (start, _) = line.split_at(end);
    // One word that is longer than all of this has to be cut somewhere.
    let whole = start.rsplit_once(' ').filter(|_| letter != ' ');
    let start = whole.map_or(start, |(words, _)| words);
    format!("{start}...")
}

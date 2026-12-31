//! What a worker says, taken apart: what it marks as done, blocked or next, and the rest.

/// The most letters of a text in an overview.
const LONGEST: usize = 400;

/// The marks of a list item.
const BULLETS: [&str; 4] = ["- ", "* ", "+ ", "• "];

/// One message. A list is missing if the worker did not use that marker, and empty if it wrote that
/// there is nothing, as in "Blocked: none".
#[derive(Debug, Default)]
pub(super) struct Speech {
    pub(super) done: Option<Vec<String>>,
    pub(super) blocked: Option<Vec<String>>,
    pub(super) next: Option<Vec<String>>,
    /// The first paragraph without the lines that have a marker.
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
        // A marker with nothing behind it is the heading of the list below it.
        let mut list = None;
        let mut others = Vec::new();
        for line in message.lines().map(str::trim) {
            if let Some((marker, text)) = marked(line) {
                speech.mark(marker, text);
                list = text.is_empty().then_some(marker);
            } else if let (Some(marker), Some(item)) = (list, item(line)) {
                speech.mark(marker, item);
            } else {
                list = list.filter(|_| line.is_empty());
                others.push(line);
            }
        }
        let mut paragraphs = others.split(|line| line.is_empty() || line.starts_with('#'));
        if let Some(lines) = paragraphs.find(|lines| !lines.is_empty()) {
            let paragraph = lines.join(" ");
            speech.text = Some(cut(&paragraph));
            speech.opening = Some(cut(sentence(item(&paragraph).unwrap_or(&paragraph))));
        }
        speech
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

fn is_nothing(text: &str) -> bool {
    let text = text.trim_end_matches('.');
    let words = ["", "n/a", "no", "none", "nothing"];
    words.iter().any(|word| text.eq_ignore_ascii_case(word))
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

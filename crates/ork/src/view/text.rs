//! Lines of styled text, measured in the columns that a terminal gives them.

/// How a text stands out. The colours are those of the terminal's own theme.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Tone {
    #[default]
    Plain,
    Strong,
    Dim,
    Good,
    Warning,
    Bad,
}

impl Tone {
    /// What switches it on. Without colours, only the weight of the letters is left.
    fn code(self, has_colours: bool) -> Option<&'static str> {
        match (self, has_colours) {
            (Self::Plain, _) | (Self::Good, false) => None,
            (Self::Strong, _) | (Self::Warning | Self::Bad, false) => Some("1"),
            (Self::Dim, _) => Some("2"),
            (Self::Good, true) => Some("32"),
            (Self::Warning, true) => Some("1;33"),
            (Self::Bad, true) => Some("1;31"),
        }
    }
}

/// One line of a page. No text in it can command the terminal.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Line {
    spans: Vec<(Tone, String)>,
}

impl Line {
    pub(super) fn of(tone: Tone, text: &str) -> Self {
        Self::default().with(tone, text)
    }

    pub(super) fn with(mut self, tone: Tone, text: &str) -> Self {
        let text: String = text.chars().filter(|it| !is_hidden(*it)).collect();
        if !text.is_empty() {
            self.spans.push((tone, text));
        }
        self
    }

    /// Goes on at a column, if the line is not there yet.
    pub(super) fn at(self, column: usize) -> Self {
        let gap = column.saturating_sub(self.width());
        self.with(Tone::Plain, &" ".repeat(gap))
    }

    pub(super) fn indented(mut self, columns: usize) -> Self {
        if columns > 0 && !self.spans.is_empty() {
            self.spans.insert(0, (Tone::Plain, " ".repeat(columns)));
        }
        self
    }

    /// As much of it as fits.
    pub(super) fn clipped(self, room: usize) -> Self {
        let mut left = room;
        let mut fits = |letter: &char| {
            let rest = left.checked_sub(columns(*letter));
            left = rest.unwrap_or_default();
            rest.is_some()
        };
        let spans = self.spans.into_iter().map(|(tone, text)| {
            let text = text.chars().take_while(&mut fits).collect();
            (tone, text)
        });
        Self {
            spans: spans.collect(),
        }
    }

    pub(super) fn width(&self) -> usize {
        self.spans.iter().map(|(_, text)| width(text)).sum()
    }

    /// The line as a terminal takes it.
    pub(crate) fn encode(&self, has_colours: bool) -> String {
        let spans = self.spans.iter().map(|(tone, text)| {
            tone.code(has_colours)
                .map_or_else(|| text.clone(), |code| format!("\x1b[{code}m{text}\x1b[0m"))
        });
        spans.collect()
    }

    /// The bare letters.
    #[cfg(test)]
    pub(super) fn text(&self) -> String {
        self.spans.iter().map(|(_, text)| text.as_str()).collect()
    }

    /// The tone of the text that has these words in it.
    #[cfg(test)]
    pub(super) fn tone_of(&self, words: &str) -> Option<Tone> {
        let mut spans = self.spans.iter();
        spans.find(|it| it.1.contains(words)).map(|it| it.0)
    }
}

/// Breaks a text between words. Its own line breaks and the space in front of a line stay.
pub(super) fn wrap(text: &str, room: usize) -> Vec<String> {
    let lines = text.trim_end().lines();
    lines.flat_map(|line| wrap_line(line, room)).collect()
}

fn wrap_line(text: &str, room: usize) -> Vec<String> {
    let (mut lines, mut line) = (Vec::new(), String::new());
    for piece in untab(text).split_inclusive(' ') {
        let word = piece.trim_end();
        if width(&line) + width(word) > room {
            if !line.trim().is_empty() {
                lines.push(line.trim_end().to_owned());
            }
            let mut parts = chop(word, room);
            line = parts.pop().unwrap_or_default();
            lines.append(&mut parts);
        } else {
            line.push_str(word);
        }
        line.push_str(piece.get(word.len()..).unwrap_or_default());
    }
    lines.push(line.trim_end().to_owned());
    lines
}

/// The same, but of a text that needs more lines than these only the start.
pub(super) fn wrap_within(text: &str, room: usize, most: usize) -> (Vec<String>, bool) {
    let mut lines = wrap(text, room);
    let is_cut = lines.len() > most;
    lines.truncate(most);
    if is_cut && let Some(last) = lines.last_mut() {
        // This is longer than the room, or ends with the mark all the same.
        *last = cut(&format!("{last}…"), room);
    }
    (lines, is_cut)
}

/// Breaks a line where the terminal ends, as a terminal does. Nothing is left out.
pub(super) fn chop(line: &str, room: usize) -> Vec<String> {
    let (mut lines, mut part, mut used) = (Vec::new(), String::new(), 0);
    for letter in untab(line).chars() {
        let columns = columns(letter);
        if used + columns > room && used > 0 {
            lines.push(std::mem::take(&mut part));
            used = 0;
        }
        part.push(letter);
        used += columns;
    }
    lines.push(part);
    lines
}

/// The first line of a text, as far as it fits.
pub(super) fn cut(text: &str, room: usize) -> String {
    let mut lines = text.lines().map(untab);
    let mut filled = lines.by_ref().filter(|line| !line.trim().is_empty());
    let first = filled.next().unwrap_or_default();
    if width(&first) <= room {
        return first;
    }
    let mut parts = chop(&first, room.saturating_sub(1)).into_iter();
    let start = parts.next().unwrap_or_default();
    format!("{}…", start.trim_end())
}

/// Puts spaces in place of tabs, up to the next column that a tab leads to.
fn untab(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for piece in line.split_inclusive('\t') {
        out.push_str(piece.trim_end_matches('\t'));
        if piece.ends_with('\t') {
            let gap = 8 - width(&out) % 8;
            out.push_str(&" ".repeat(gap));
        }
    }
    out
}

/// True for a letter that commands the terminal, or turns the direction of the text around it.
fn is_hidden(letter: char) -> bool {
    letter.is_control() || matches!(letter, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

pub(super) fn width(text: &str) -> usize {
    text.chars().map(columns).sum()
}

/// How many columns a letter takes. Terminals differ about the rare ones that are missing here, and
/// then a line is a little shorter or is cut at the edge.
fn columns(letter: char) -> usize {
    // Between the first edge and the second one, between the third and the fourth, and so on.
    let is_in = |edges: &[u32]| edges.partition_point(|it| *it <= u32::from(letter)) % 2 == 1;
    match letter {
        ' '..='~' => 1,
        _ if letter.is_control() || is_in(COMBINING) => 0,
        _ if is_in(WIDE) => 2,
        _ => 1,
    }
}

/// Letters that change the one before them, and marks that nobody sees: the first of a range, and the
/// first one after it.
const COMBINING: &[u32] = &[
    0x0300, 0x0370, 0x0483, 0x048a, 0x0591, 0x05be, 0x05bf, 0x05c8, 0x0610, 0x061b, 0x064b, 0x0660,
    0x0670, 0x0671, 0x06d6, 0x06dd, 0x06df, 0x06e5, 0x0900, 0x0903, 0x093c, 0x093d, 0x0941, 0x0949,
    0x094d, 0x094e, 0x0e31, 0x0e32, 0x0e34, 0x0e3b, 0x0e47, 0x0e4f, 0x1160, 0x1200, 0x1ab0, 0x1b00,
    0x1dc0, 0x1e00, 0x200b, 0x2010, 0x202a, 0x202f, 0x2060, 0x2070, 0x20d0, 0x20f1, 0x302a, 0x3030,
    0x3099, 0x309b, 0xfe00, 0xfe10, 0xfe20, 0xfe30, 0xfeff, 0xff00, 0xe0000, 0xe01f0,
];

/// Letters that take two columns: East Asian ones, and the symbols that are pictures.
const WIDE: &[u32] = &[
    0x1100, 0x1160, 0x231a, 0x231c, 0x2329, 0x232b, 0x23e9, 0x23ed, 0x23f0, 0x23f1, 0x23f3, 0x23f4,
    0x25fd, 0x25ff, 0x2614, 0x2616, 0x2648, 0x2654, 0x267f, 0x2680, 0x2693, 0x2694, 0x26a1, 0x26a2,
    0x26aa, 0x26ac, 0x26bd, 0x26bf, 0x26c4, 0x26c6, 0x26ce, 0x26cf, 0x26d4, 0x26d5, 0x26ea, 0x26eb,
    0x26f2, 0x26f4, 0x26f5, 0x26f6, 0x26fa, 0x26fb, 0x26fd, 0x26fe, 0x2705, 0x2706, 0x270a, 0x270c,
    0x2728, 0x2729, 0x274c, 0x274d, 0x274e, 0x274f, 0x2753, 0x2756, 0x2757, 0x2758, 0x2795, 0x2798,
    0x27b0, 0x27b1, 0x27bf, 0x27c0, 0x2b1b, 0x2b1d, 0x2b50, 0x2b51, 0x2b55, 0x2b56, 0x2e80, 0x303f,
    0x3041, 0xa4d0, 0xa960, 0xa980, 0xac00, 0xd7a4, 0xf900, 0xfb00, 0xfe10, 0xfe1a, 0xfe30, 0xfe70,
    0xff00, 0xff61, 0xffe0, 0xffe7, 0x16fe0, 0x18d09, 0x1aff0, 0x1b2fc, 0x1f004, 0x1f005, 0x1f0cf,
    0x1f0d0, 0x1f18e, 0x1f18f, 0x1f191, 0x1f19b, 0x1f200, 0x1f321, 0x1f32d, 0x1f336, 0x1f337,
    0x1f37d, 0x1f37e, 0x1f394, 0x1f3a0, 0x1f3cb, 0x1f3cf, 0x1f3d4, 0x1f3e0, 0x1f3f1, 0x1f3f4,
    0x1f3f5, 0x1f3f8, 0x1f43f, 0x1f440, 0x1f441, 0x1f442, 0x1f4fd, 0x1f4ff, 0x1f53e, 0x1f54b,
    0x1f568, 0x1f57a, 0x1f57b, 0x1f595, 0x1f597, 0x1f5a4, 0x1f5a5, 0x1f5fb, 0x1f650, 0x1f680,
    0x1f6c6, 0x1f6cc, 0x1f6cd, 0x1f6d0, 0x1f6d3, 0x1f6d5, 0x1f6e0, 0x1f6eb, 0x1f6ed, 0x1f6f4,
    0x1f6fd, 0x1f7e0, 0x1f7f1, 0x1f90c, 0x1fa00, 0x1fa70, 0x1fb00, 0x20000, 0x3fffe,
];

#[cfg(test)]
mod tests {
    use super::{COMBINING, Line, Tone, WIDE, chop, cut, width, wrap, wrap_within};

    #[test]
    fn the_ranges_are_in_order() {
        for edges in [COMBINING, WIDE] {
            assert!(edges.is_sorted_by(|one, next| one < next) && edges.len() % 2 == 0);
        }
    }

    #[test]
    fn a_text_is_as_wide_as_a_terminal_shows_it() {
        for (text, columns) in [
            ("abc", 3),
            ("é…✓•", 4),
            ("e\u{301}", 1),
            ("日本語", 6),
            ("한글", 4),
            ("🚀 go", 5),
            ("a\u{200b}b\u{fe0f}", 2),
            ("\x1b\u{9b}", 0),
        ] {
            assert_eq!(width(text), columns, "{text:?}");
        }
    }

    #[test]
    fn a_text_breaks_between_words_and_long_words_break_anywhere() {
        assert_eq!(wrap("one two three", 8), ["one two", "three"]);
        assert_eq!(
            wrap("one two\n\n  - three four\n", 9),
            ["one two", "", "  - three", "four"]
        );
        assert_eq!(
            wrap("go abcdefghij on", 4),
            ["go", "abcd", "efgh", "ij", "on"]
        );
        assert_eq!(wrap("日本語の長い文", 5), ["日本", "語の", "長い", "文"]);
        assert_eq!(wrap("exactly", 7), ["exactly"]);
        assert_eq!(wrap("one  two", 4), ["one", "two"]);
        assert_eq!(wrap("abcd efg", 4), ["abcd", "efg"]);
        assert_eq!(wrap(" \n", 7).len(), 0);
    }

    #[test]
    fn a_text_that_goes_on_says_so() {
        assert_eq!(wrap_within("one two", 5, 2).0, ["one", "two"]);
        let (lines, is_cut) = wrap_within("one two three", 5, 2);
        assert_eq!((lines, is_cut), (vec!["one".into(), "two…".into()], true));
        assert_eq!(wrap_within("abcdefgh", 4, 1).0, ["abc…"]);
        assert_eq!(cut("\none two\nthree", 7), "one two");
        assert_eq!(cut("one two", 5), "one…");
        assert_eq!(cut("日本語", 5), "日本…");
        assert_eq!(cut("日本語", 4), "日…");
    }

    #[test]
    fn a_line_that_is_chopped_keeps_everything() {
        assert_eq!(chop("ab  cd e", 4), ["ab  ", "cd e"]);
        assert_eq!(chop("日本語", 5), ["日本", "語"]);
        assert_eq!(chop("a\tb", 20), ["a       b"]);
        assert_eq!(chop("", 4), [""]);
        // Too narrow for even one letter, it still ends.
        assert_eq!(chop("日本", 1), ["日", "本"]);
    }

    #[test]
    fn a_line_holds_nothing_that_commands_a_terminal() {
        let line = Line::of(Tone::Bad, "a\x1b[2J\u{9b}b\x07\r\nc").at(8);
        assert_eq!(line.text(), "a[2Jbc  ");
        assert_eq!(line.encode(true), "\x1b[1;31ma[2Jbc\x1b[0m  ");
        assert_eq!(line.clone().clipped(3).text(), "a[2");
        assert_eq!(Line::of(Tone::Plain, "日本").clipped(3).text(), "日");
        assert_eq!(line.encode(false), "\x1b[1ma[2Jbc\x1b[0m  ");
        let good = Line::of(Tone::Good, "yes");
        assert_eq!(
            (good.encode(true), good.encode(false)),
            ("\x1b[32myes\x1b[0m".into(), "yes".into())
        );
    }
}

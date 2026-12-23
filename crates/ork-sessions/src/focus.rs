//! What a session is doing, as one line.

use std::{fmt, io};

/// The most characters that fit beside the rest of a session in a list.
const LONGEST: usize = 100;

/// Why a session could not say what it is doing.
#[derive(Debug)]
pub enum FocusError {
    /// The text has this many characters.
    TooLong(usize),
    Store(io::Error),
}

/// The text without line breaks and control characters. Other agents read it among their own
/// instructions, so it stays one line of theirs.
pub(crate) fn line(text: &str) -> Result<String, FocusError> {
    let line = clean(text);
    match line.chars().count() {
        count if count > LONGEST => Err(FocusError::TooLong(count)),
        _ => Ok(line),
    }
}

/// The first non-empty line of a text, cut to the length of a caption.
pub fn caption(text: &str) -> String {
    let first = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default();
    let line = clean(first);
    if line.chars().count() <= LONGEST {
        return line;
    }
    let kept: String = line.chars().take(LONGEST - 3).collect();
    format!("{kept}...")
}

fn clean(text: &str) -> String {
    let words = text.split(|letter: char| letter.is_whitespace() || letter.is_control());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join(" ")
}

impl From<io::Error> for FocusError {
    fn from(error: io::Error) -> Self {
        Self::Store(error)
    }
}

impl fmt::Display for FocusError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong(count) => {
                write!(formatter, "it has {count} characters, and {LONGEST} fit")
            }
            Self::Store(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for FocusError {}

#[cfg(test)]
mod tests {
    use super::{LONGEST, caption, line};

    #[test]
    fn a_text_becomes_one_line() {
        for (text, expected) in [
            ("fixing the parser", "fixing the parser"),
            ("  fixing\n\tthe   parser\r\n", "fixing the parser"),
            ("red\u{1b}[31m", "red [31m"),
            (" \n ", ""),
        ] {
            assert_eq!(line(text).unwrap(), expected, "{text:?}");
        }
    }

    #[test]
    fn a_long_text_is_refused() {
        assert_eq!(line(&"é".repeat(LONGEST)).unwrap().chars().count(), LONGEST);
        let error = line(&"é".repeat(LONGEST + 1)).unwrap_err();
        assert_eq!(error.to_string(), "it has 101 characters, and 100 fit");
    }

    #[test]
    fn a_caption_takes_the_first_line_and_cuts_long_ones() {
        assert_eq!(
            caption("\n  Fix\tthe  parser.\n\nMore details."),
            "Fix the parser."
        );
        assert_eq!(caption(&"é".repeat(LONGEST)).chars().count(), LONGEST);
        let cut = caption(&format!("{}\nsecond", "a".repeat(LONGEST + 20)));
        assert_eq!(cut.chars().count(), LONGEST);
        assert!(cut.ends_with("..."), "{cut}");
        assert!(line(&cut).is_ok());
    }
}

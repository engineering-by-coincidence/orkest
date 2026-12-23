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
    let words = text.split(|letter: char| letter.is_whitespace() || letter.is_control());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let line = words.join(" ");
    match line.chars().count() {
        count if count > LONGEST => Err(FocusError::TooLong(count)),
        _ => Ok(line),
    }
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
    use super::{LONGEST, line};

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
}

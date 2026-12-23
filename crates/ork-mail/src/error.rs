//! Why a message could not be sent.

use std::{fmt, io};

use crate::LONGEST;

#[derive(Debug)]
pub enum MailError {
    Empty,
    /// The message has this many bytes, with the marks of its lines.
    TooLong(usize),
    Store(io::Error),
}

impl From<io::Error> for MailError {
    fn from(error: io::Error) -> Self {
        Self::Store(error)
    }
}

impl fmt::Display for MailError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(formatter, "it is empty"),
            Self::TooLong(length) => write!(
                formatter,
                "its reader would get {length} bytes, and {LONGEST} fit; put it into a file and send the \
                 path"
            ),
            Self::Store(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for MailError {}

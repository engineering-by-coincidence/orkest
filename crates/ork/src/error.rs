//! Every way a command can fail.

use std::fmt;
use std::io;

use ork_home::HomeError;

#[derive(Debug)]
pub(crate) enum Error {
    Home(HomeError),
    Encode(serde_json::Error),
    Write(io::Error),
    Run(String, io::Error),
    Event(serde_json::Error),
}

impl Error {
    /// True when whoever was reading the output went away, which is not a failure.
    pub(crate) fn is_closed_pipe(&self) -> bool {
        let kind = match self {
            Self::Home(_) | Self::Run(..) | Self::Event(_) => None,
            Self::Encode(error) => error.io_error_kind(),
            Self::Write(error) => Some(error.kind()),
        };
        kind == Some(io::ErrorKind::BrokenPipe)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Home(error) => error.fmt(formatter),
            Self::Encode(error) => write!(formatter, "could not encode the report: {error}"),
            Self::Write(error) => write!(formatter, "could not write the report: {error}"),
            Self::Event(error) => write!(formatter, "could not read the hook event: {error}"),
            Self::Run(command, error) => write!(formatter, "could not run {command}: {error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<HomeError> for Error {
    fn from(error: HomeError) -> Self {
        Self::Home(error)
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::Encode(error)
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Write(error)
    }
}

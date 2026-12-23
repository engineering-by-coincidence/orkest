//! Every way a command can fail.

use std::fmt;
use std::io;

use ork_home::HomeError;
use ork_mail::MailError;
use ork_sessions::FocusError;

#[derive(Debug)]
pub(crate) enum Error {
    Home(HomeError),
    Encode(serde_json::Error),
    Write(io::Error),
    Input(io::Error),
    Run(String, io::Error),
    Event(serde_json::Error),
    NotACheck(String),
    NotOnPath(String),
    NoHarness,
    NoWorker(Vec<&'static str>),
    Gate(io::Error),
    Record(io::Error),
    Look(io::Error),
    NoSession,
    UnknownSession(String),
    Focus(FocusError),
    Send(MailError),
    Mailbox(io::Error),
    NoRecipient { to: String, others: Vec<String> },
    NoMessage(String),
    Tool(serde_json::Error),
}

impl Error {
    /// True when whoever was reading the output went away, which is not a failure.
    pub(crate) fn is_closed_pipe(&self) -> bool {
        let kind = match self {
            Self::Encode(error) => error.io_error_kind(),
            Self::Write(error) => Some(error.kind()),
            _ => None,
        };
        kind == Some(io::ErrorKind::BrokenPipe)
    }

    /// True when an agent may not write the files of ork, as in the sandbox of its harness.
    fn is_forbidden(&self) -> bool {
        match self {
            Self::Focus(FocusError::Store(error))
            | Self::Send(MailError::Store(error))
            | Self::Mailbox(error) => matches!(
                error.kind(),
                io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
            ),
            _ => false,
        }
    }

    fn describe(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Home(error) => write!(formatter, "{error}"),
            Self::Encode(error) => write!(formatter, "could not encode the report: {error}"),
            Self::Write(error) => write!(formatter, "could not write the report: {error}"),
            Self::Input(error) => write!(formatter, "could not read standard input: {error}"),
            Self::Event(error) => write!(formatter, "could not read the hook event: {error}"),
            Self::Run(command, error) => write!(formatter, "could not run {command}: {error}"),
            Self::NotOnPath(program) => write!(
                formatter,
                "the harnesses would call `{program}`, and on your PATH that is missing or another \
                 program; put this one there first"
            ),
            Self::NoHarness => write!(formatter, "found no harness on this machine"),
            Self::NoWorker(programs) => {
                write!(formatter, "not on your PATH: {}", programs.join(", "))
            }
            Self::Gate(error) => write!(formatter, "could not create the gate: {error}"),
            Self::Record(error) => write!(formatter, "could not record the session: {error}"),
            Self::Look(error) => write!(formatter, "could not look up the state: {error}"),
            Self::NoSession => write!(
                formatter,
                "this is for the agent of a session, and none started this command"
            ),
            Self::UnknownSession(program) => write!(
                formatter,
                "the hooks have not reported this session; they do at its next prompt, unless \
                 `{program} setup --check` finds something wrong"
            ),
            Self::Focus(error) => write!(formatter, "could not set the text: {error}"),
            Self::Send(error) => write!(formatter, "could not send the message: {error}"),
            Self::Mailbox(error) => write!(formatter, "could not open the mailbox: {error}"),
            Self::NoRecipient { to, others } => {
                write!(formatter, "`{to}` is no other open session")?;
                let introduction = if others.is_empty() {
                    ", and there is none"
                } else {
                    "; these are:"
                };
                write!(formatter, "{introduction}")?;
                others
                    .iter()
                    .try_for_each(|it| write!(formatter, "\n  {it}"))
            }
            Self::NoMessage(id) => {
                write!(formatter, "this session has no message with the id `{id}`")
            }
            Self::Tool(error) => write!(formatter, "could not read the call: {error}"),
            Self::NotACheck(command) => write!(
                formatter,
                "the gate only runs a test, a build or a check that ends by itself, and this does \
                 not look like one: {command}\nRun it without the gate. If there is a test, build or \
                 check inside it, put the gate right in front of that."
            ),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.describe(formatter)?;
        if self.is_forbidden() {
            formatter
                .write_str("\nIn a sandbox, use the tools of the MCP server `ork` instead.")?;
        }
        Ok(())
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

//! Every way a command can fail.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use ork_delegation::{Refusal, RunError};
use ork_harness::Worker;
use ork_home::HomeError;
use ork_mail::MailError;
use ork_sessions::FocusError;

use crate::texts::OUTSIDE;

#[derive(Debug)]
pub(crate) enum Error {
    Home(HomeError),
    Encode(serde_json::Error),
    Write(io::Error),
    Input(io::Error),
    Run(String, io::Error),
    Event(serde_json::Error),
    NotACheck {
        command: String,
        task: Option<String>,
    },
    NotOnPath(String),
    NoHarness,
    OpenCodeDisabled,
    NoWorker(Vec<&'static str>),
    /// An agent that ork has started wants to start another one.
    IsWorker,
    NoText,
    NoDirectory(PathBuf, io::Error),
    NoRepository,
    BrokenWorktree {
        worktree: PathBuf,
        policy: PathBuf,
    },
    /// The file with what the user allows makes no sense.
    Policy(io::Error),
    NotAllowed(Refusal),
    NativeHarness {
        model: String,
        worker: Worker,
    },
    AllowanceUsedUp(String),
    /// Something about another machine, or from there.
    Remote(String),
    /// Why there is no agent in a pane, or none any more.
    Pane(String),
    /// What helps instead, if anything does.
    Delegation(RunError, Option<String>),
    Gate(io::Error),
    Quiet(String),
    Record(io::Error),
    Look(io::Error),
    NoSession,
    UnknownSession(String),
    Focus(FocusError),
    Send(MailError),
    Mailbox(io::Error),
    NoRecipient {
        to: String,
        others: Vec<String>,
    },
    AmbiguousRecipient {
        to: String,
        ids: Vec<String>,
    },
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

    /// What helps an agent that may not write the files of ork, as in the sandbox of its harness.
    fn way_out(&self) -> Option<&'static str> {
        let (error, way_out) = match self {
            Self::Focus(FocusError::Store(error))
            | Self::Send(MailError::Store(error))
            | Self::Mailbox(error) => (
                error,
                "In a sandbox, use the tools of the MCP server `ork` instead.",
            ),
            Self::Delegation(RunError::Start(error) | RunError::Tell(error), _) => (
                error,
                "In a sandbox this cannot work, because the other harness needs its own files and the \
                 network. Run the command outside of it.",
            ),
            _ => return None,
        };
        let is_forbidden = matches!(
            error.kind(),
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
        );
        is_forbidden.then_some(way_out)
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
            Self::OpenCodeDisabled => write!(formatter, "OpenCode is disabled in this ork home"),
            Self::NoWorker(programs) => {
                let names = programs.join(", ");
                write!(formatter, "not on your PATH: {names}\n{OUTSIDE}")
            }
            Self::IsWorker => write!(
                formatter,
                "you work for another agent already; tell it what you need from a third one"
            ),
            Self::NoText => write!(formatter, "there is no text"),
            Self::NoDirectory(path, error) => {
                write!(formatter, "cannot work in {}: {error}", path.display())
            }
            Self::NoRepository => write!(formatter, "this is not in a Git repository"),
            Self::BrokenWorktree { worktree, policy } => {
                broken_worktree(formatter, worktree, policy)
            }
            Self::Policy(error) => {
                write!(formatter, "could not read what the user allows: {error}")
            }
            Self::NotAllowed(refusal) => write!(formatter, "{refusal}"),
            Self::NativeHarness { model, worker } => write!(
                formatter,
                "opencode is only for models with open weights; {model} has a CLI of its own, `{}` \
                 (use --harness {})",
                worker.program(),
                worker.name()
            ),
            Self::AllowanceUsedUp(reason) | Self::Remote(reason) | Self::Pane(reason) => {
                write!(formatter, "{reason}")
            }
            Self::Delegation(error, way_out) => {
                write!(formatter, "{error}")?;
                let mut way_out = way_out.iter();
                way_out.try_for_each(|way_out| write!(formatter, "\n{way_out}"))
            }
            Self::Gate(error) => write!(formatter, "could not create the gate: {error}"),
            Self::Quiet(reason) => write!(formatter, "gate: {reason}"),
            Self::Record(error) => write!(formatter, "could not record the session: {error}"),
            Self::Look(error) => write!(formatter, "could not look up the state: {error}"),
            Self::NoSession => write!(
                formatter,
                "only the agent of a session can do this, and this command does not come from one"
            ),
            Self::UnknownSession(program) => write!(
                formatter,
                "the hooks have not reported this session; they do at its next prompt, unless \
                 `{program} setup --check` finds something wrong"
            ),
            Self::Focus(error) => write!(formatter, "could not set the text: {error}"),
            Self::Send(error) => write!(formatter, "could not send the message: {error}"),
            Self::Mailbox(error) => write!(formatter, "could not open the mailbox: {error}"),
            Self::NoRecipient { to, others } => no_recipient(formatter, to, others),
            Self::AmbiguousRecipient { to, ids } => {
                write!(
                    formatter,
                    "several open sessions are called `{to}`; send to an id instead:"
                )?;
                ids.iter().try_for_each(|it| write!(formatter, "\n  {it}"))
            }
            Self::NoMessage(id) => {
                write!(formatter, "this session has no message with the id `{id}`")
            }
            Self::Tool(error) => write!(formatter, "could not read the call: {error}"),
            Self::NotACheck { command, task } => not_a_check(formatter, command, task.as_deref()),
        }
    }
}

fn broken_worktree(
    formatter: &mut fmt::Formatter<'_>,
    worktree: &Path,
    policy: &Path,
) -> fmt::Result {
    write!(
        formatter,
        "{} has a `.git` that is not registered with a repository, so ork cannot check {}\nif this \
         worktree was moved, `git worktree repair` fixes it",
        worktree.display(),
        policy.display()
    )
}

fn not_a_check(
    formatter: &mut fmt::Formatter<'_>,
    command: &str,
    task: Option<&str>,
) -> fmt::Result {
    let what = task.map_or_else(|| "this".to_owned(), |task| format!("`{task}`"));
    let option = if task.is_some() {
        " If it is the value of an option, write `--option=value`."
    } else {
        ""
    };
    write!(
        formatter,
        "the gate only runs a test, a build or a check that ends by itself, and {what} does not \
         look like one: {command}\nRun it without the gate. If there is a test, build or check \
         inside it, put the gate right in front of that.{option}"
    )
}

fn no_recipient(formatter: &mut fmt::Formatter<'_>, to: &str, others: &[String]) -> fmt::Result {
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

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.describe(formatter)?;
        self.way_out()
            .map_or(Ok(()), |way_out| write!(formatter, "\n{way_out}"))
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

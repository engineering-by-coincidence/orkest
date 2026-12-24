//! The one directory that holds every piece of ork state.
//!
//! Nothing here reads the process environment. The binary captures it once and
//! passes the values in, so a test can choose a home without touching globals.

use std::error::Error;
use std::ffi::OsStr;
use std::fs::DirBuilder;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use std::{fmt, fs, io, thread};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::{Errno, FdFlags, fcntl_setfd};
use rustix::net::{AddressFamily, SocketAddrUnix, SocketType, sockopt};

/// Environment variable that overrides the default location.
pub const VARIABLE: &str = "ORK_HOME";

/// Directory used under the user's home when the variable is not set.
///
/// A harness can run an agent's commands in a sandbox, and the gate needs its files there too.
/// Antigravity's sandbox hides the user's home apart from a few places. This is in one of them.
pub const DEFAULT_DIRECTORY: &str = ".cache/ork";

/// How a [Home] was chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Taken from the [VARIABLE] environment variable.
    Variable,
    /// Derived from the user's home directory.
    Default,
}

impl Source {
    /// A stable name for reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Variable => VARIABLE,
            Self::Default => "default",
        }
    }
}

/// The root directory of all ork state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home {
    root: PathBuf,
    source: Source,
}

impl Home {
    /// Chooses the home from the captured value of [VARIABLE] and the user's home directory.
    ///
    /// An empty variable counts as unset. A relative path is refused, because state
    /// that moves with the working directory ends up in the wrong project.
    pub fn resolve(variable: Option<&OsStr>, user_home: Option<&Path>) -> Result<Self, HomeError> {
        if let Some(value) = variable.filter(|value| !value.is_empty()) {
            return Ok(Self {
                root: absolute(Path::new(value))?,
                source: Source::Variable,
            });
        }
        let user_home = user_home.ok_or(HomeError::NoUserHome)?;
        Ok(Self {
            root: absolute(user_home)?.join(DEFAULT_DIRECTORY),
            source: Source::Default,
        })
    }

    /// The directory itself. Resolving a home does not create it.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// How the directory was chosen.
    pub fn source(&self) -> Source {
        self.source
    }
}

/// Creates a directory of ork, and those above it. Command lines, messages and output can hold
/// secrets, so only the user may read it.
pub fn create_private(directory: &Path) -> io::Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(directory)
}

/// A path in the same directory, for a file that will be put in this place when it is whole. Each call
/// gets another one, because several threads of a program can want to do that at once.
pub fn beside(path: &Path) -> PathBuf {
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let call = CALLS.fetch_add(1, Ordering::Relaxed);
    path.with_extension(format!("{}-{call}", std::process::id()))
}

/// Puts a file in place in one step, so that nobody reads half of it.
pub fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    let new = beside(path);
    let result = fs::write(&new, content).and_then(|()| fs::rename(&new, path));
    result.map_err(|error| {
        let _ = fs::remove_file(&new);
        at(path, &error)
    })
}

/// The same error with the path that it is about.
pub fn at(path: &Path, error: &io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

/// How much time is left before `deadline`, or `TimedOut` once it has passed.
pub fn remaining(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
        .ok_or_else(|| io::ErrorKind::TimedOut.into())
}

/// Connects to a Unix socket without waiting past `deadline`, also when the listener's backlog is full.
pub fn connect_until(path: &Path, deadline: Instant) -> io::Result<UnixStream> {
    let _ = remaining(deadline)?;
    let address = SocketAddrUnix::new(path).map_err(io::Error::from)?;
    let fd = rustix::net::socket(AddressFamily::UNIX, SocketType::STREAM, None)?;
    fcntl_setfd(&fd, FdFlags::CLOEXEC)?;
    let stream = UnixStream::from(fd);
    stream.set_nonblocking(true)?;
    loop {
        match rustix::net::connect(&stream, &address) {
            Ok(()) => break,
            Err(Errno::INTR) => _ = remaining(deadline)?,
            Err(Errno::INPROGRESS | Errno::ALREADY) => {
                wait_writable(&stream, deadline)?;
                break;
            }
            Err(Errno::AGAIN) => thread::sleep(remaining(deadline)?.min(Duration::from_millis(5))),
            Err(error) => return Err(error.into()),
        }
    }
    stream.set_nonblocking(false)?;
    Ok(stream)
}

fn wait_writable(stream: &UnixStream, deadline: Instant) -> io::Result<()> {
    loop {
        let timeout = Timespec::try_from(remaining(deadline)?)
            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?;
        match poll(&mut [PollFd::new(stream, PollFlags::OUT)], Some(&timeout)) {
            Ok(0) => return Err(io::ErrorKind::TimedOut.into()),
            Ok(_) => return sockopt::socket_error(stream)?.map_err(Into::into),
            Err(Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
    }
}

fn absolute(path: &Path) -> Result<PathBuf, HomeError> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Err(HomeError::NotAbsolute(path.to_path_buf()))
    }
}

/// Why no home could be chosen.
#[derive(Debug, PartialEq, Eq)]
pub enum HomeError {
    /// The configured location is a relative path.
    NotAbsolute(PathBuf),
    /// The variable is unset and the user has no home directory.
    NoUserHome,
}

impl fmt::Display for HomeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAbsolute(path) => {
                write!(
                    formatter,
                    "the ork home must be an absolute path, got {}",
                    path.display()
                )
            }
            Self::NoUserHome => {
                write!(
                    formatter,
                    "no home directory found; set {VARIABLE} to an absolute path"
                )
            }
        }
    }
}

impl Error for HomeError {}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::{Path, PathBuf};

    use super::{Home, HomeError, Source};

    #[test]
    fn the_variable_wins_over_the_user_home() {
        let home = Home::resolve(
            Some(OsStr::new("/state")),
            Some(Path::new("/users/someone")),
        );
        let home = home.unwrap();
        assert_eq!(home.root(), Path::new("/state"));
        assert_eq!(home.source(), Source::Variable);
    }

    #[test]
    fn an_empty_variable_counts_as_unset() {
        let home = Home::resolve(Some(OsStr::new("")), Some(Path::new("/users/someone"))).unwrap();
        assert_eq!(home.root(), Path::new("/users/someone/.cache/ork"));
        assert_eq!(home.source(), Source::Default);
    }

    #[test]
    fn a_relative_variable_is_refused() {
        let refused = Home::resolve(Some(OsStr::new("state")), Some(Path::new("/users/someone")));
        assert_eq!(refused, Err(HomeError::NotAbsolute(PathBuf::from("state"))));
    }

    #[test]
    fn a_missing_user_home_is_reported() {
        assert_eq!(Home::resolve(None, None), Err(HomeError::NoUserHome));
    }
}

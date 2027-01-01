//! Running Git in a worktree, within a time limit.

use std::fmt;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process_group};

/// Enough for well over a hundred thousand paths, while keeping a runaway child from filling memory.
const MAX_STDOUT: usize = 8 * 1024 * 1024;
const MAX_STDERR: usize = 64 * 1024;

/// How long to wait for buffered pipe bytes after the process has already exited.
const DRAIN_AFTER_EXIT: Duration = Duration::from_millis(200);

/// Repository-local variables printed by `git rev-parse --local-env-vars`, sorted.
///
/// `ork` can run inside a Git hook where these point at another repository; clearing them lets
/// Git inspect `main` instead.
pub(crate) const LOCAL_ENV_VARS: [&str; 15] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_CONFIG",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_PARAMETERS",
    "GIT_DIR",
    "GIT_GRAFT_FILE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PREFIX",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
];

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum GitError {
    Missing,
    TimedOut,
    TooMany,
    Failed(String),
}

struct Output {
    code: Option<i32>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    truncated: bool,
}

impl From<io::Error> for GitError {
    fn from(error: io::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

impl fmt::Display for GitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Missing => "git is not on PATH",
            Self::TimedOut => "git took too long",
            Self::TooMany => "git said too much",
            Self::Failed(reason) => reason,
        })
    }
}

/// What a Git command prints, if it succeeds.
pub(crate) fn text(
    git: Option<&Path>,
    directory: &Path,
    arguments: &[&str],
    deadline: Instant,
) -> Result<String, GitError> {
    let output = run(git, directory, arguments, b"", deadline)?;
    if output.code != Some(0) {
        return Err(GitError::Failed(complaint(&output)));
    }
    if output.truncated {
        return Err(GitError::TooMany);
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Keeps only the paths among `paths` that Git leaves untracked and ignores in `worktree`.
pub(crate) fn filter_ignored(
    git: Option<&Path>,
    worktree: &Path,
    paths: &[String],
    deadline: Instant,
) -> Result<Vec<String>, GitError> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let mut input = Vec::new();
    for path in paths {
        input.extend_from_slice(path.as_bytes());
        input.push(0);
    }
    let arguments = ["check-ignore", "-v", "-n", "-z", "--stdin"];
    let output = run(git, worktree, &arguments, &input, deadline)?;
    if !matches!(output.code, Some(0 | 1)) || output.truncated {
        return Err(GitError::Failed(complaint(&output)));
    }
    parse_checked(&output, paths.len())
}

/// Lists the untracked files in `main` that `.worktreeinclude` selects and Git also ignores.
pub(crate) fn included(
    git: Option<&Path>,
    main: &Path,
    deadline: Instant,
) -> Result<Vec<String>, GitError> {
    let arguments = [
        "ls-files",
        "-z",
        "--others",
        "--ignored",
        "--exclude-from=.worktreeinclude",
    ];
    let output = run(git, main, &arguments, b"", deadline)?;
    if output.code != Some(0) {
        return Err(GitError::Failed(complaint(&output)));
    }
    if output.truncated {
        return Err(GitError::TooMany);
    }
    let candidates: Vec<String> = output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
        .filter_map(|entry| std::str::from_utf8(entry).ok())
        .map(str::to_owned)
        .collect();
    filter_ignored(git, main, &candidates, deadline)
}

fn parse_checked(output: &Output, expected: usize) -> Result<Vec<String>, GitError> {
    let Some(body) = output.stdout.strip_suffix(b"\0") else {
        return Err(GitError::Failed(complaint(output)));
    };
    let fields: Vec<&[u8]> = body.split(|byte| *byte == 0).collect();
    let (chunks, remainder) = fields.as_chunks::<4>();
    if !remainder.is_empty() || chunks.len() != expected {
        return Err(GitError::Failed(complaint(output)));
    }
    let mut ignored = Vec::new();
    for [_, _, pattern, pathname] in chunks {
        if !pattern.is_empty()
            && !pattern.starts_with(b"!")
            && let Ok(path) = std::str::from_utf8(pathname)
        {
            ignored.push(path.to_owned());
        }
    }
    Ok(ignored)
}

fn run(
    git: Option<&Path>,
    main: &Path,
    arguments: &[&str],
    input: &[u8],
    deadline: Instant,
) -> Result<Output, GitError> {
    let git = git.ok_or(GitError::Missing)?;
    if Instant::now() >= deadline {
        return Err(GitError::TimedOut);
    }
    let mut command = Command::new(git);
    command
        .args(arguments)
        .current_dir(main)
        .process_group(0)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for variable in LOCAL_ENV_VARS {
        command.env_remove(variable);
    }
    let mut child = command
        .spawn()
        .map_err(|error| GitError::Failed(error.to_string()))?;
    feed(child.stdin.take(), input);
    let stdout = drain(child.stdout.take(), MAX_STDOUT);
    let stderr = drain(child.stderr.take(), MAX_STDERR);
    let status = wait(&mut child, deadline)?;
    let (stdout, truncated) = stdout.recv_timeout(DRAIN_AFTER_EXIT).unwrap_or_default();
    let (stderr, _) = stderr.recv_timeout(DRAIN_AFTER_EXIT).unwrap_or_default();
    Ok(Output {
        code: status.code(),
        stdout,
        stderr,
        truncated,
    })
}

fn feed(stdin: Option<impl Write + Send + 'static>, input: &[u8]) {
    let Some(mut stdin) = stdin else {
        return;
    };
    if input.is_empty() {
        return;
    }
    let bytes = input.to_vec();
    thread::spawn(move || {
        let _ = stdin.write_all(&bytes);
    });
}

fn drain(source: Option<impl Read + Send + 'static>, limit: usize) -> Receiver<(Vec<u8>, bool)> {
    let (sender, receiver) = mpsc::channel();
    if let Some(source) = source {
        thread::spawn(move || {
            let _ = sender.send(read_capped(source, limit));
        });
    }
    receiver
}

fn read_capped(source: impl Read, limit: usize) -> (Vec<u8>, bool) {
    let mut reader = BufReader::new(source);
    let mut collected = Vec::new();
    let mut truncated = false;
    while let Ok(chunk) = reader.fill_buf() {
        let len = chunk.len();
        if len == 0 {
            break;
        }
        let room = limit.saturating_sub(collected.len());
        if let Some(kept) = chunk.get(..len.min(room)) {
            collected.extend_from_slice(kept);
        }
        truncated |= len > room;
        reader.consume(len);
    }
    (collected, truncated)
}

fn wait(child: &mut Child, deadline: Instant) -> Result<ExitStatus, GitError> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() >= deadline => {
                let _ = kill_process_group(Pid::from_child(child), Signal::KILL);
                let _ = child.kill();
                let _ = child.wait();
                return Err(GitError::TimedOut);
            }
            Ok(None) => thread::sleep(Duration::from_millis(5)),
            Err(error) => return Err(GitError::Failed(error.to_string())),
        }
    }
}

fn complaint(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    if let Some(line) = stderr.lines().map(str::trim).rfind(|line| !line.is_empty()) {
        return line.to_owned();
    }
    match output.code {
        Some(code) => format!("exit status {code}"),
        None => "terminated by signal".to_owned(),
    }
}

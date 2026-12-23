//! Programs of a harness, which may refuse or hang.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use std::{error, fmt, io, thread};

use rustix::process::{Pid, Signal, kill_process_group};
use serde_json::Value;

/// How long a program may take that asks nobody else. The slowest one took 0.1 seconds in a test.
const PATIENCE: Duration = Duration::from_secs(3);

/// How long to wait for the rest of its output when it has ended. All of it is there by then, but
/// something that the program left behind can keep the pipe open for ever.
const LAST: Duration = Duration::from_secs(1);

/// Why a program did not do what it was asked for. Whoever shows this names the program first.
#[derive(Debug)]
pub enum CallError {
    /// It said no, and this is why.
    Refused(String),
    Slow,
    Broken(io::Error),
}

/// Runs a program to its end and returns what it wrote.
pub(crate) fn run(command: &mut Command) -> Result<Vec<u8>, CallError> {
    run_with(command, "", PATIENCE)
}

/// The same for a program that reads something, or takes its time.
pub(crate) fn run_with(
    command: &mut Command,
    input: &str,
    patience: Duration,
) -> Result<Vec<u8>, CallError> {
    let command = command
        .current_dir("/")
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut process = command.spawn().map_err(CallError::Broken)?;
    let group = Group::of(&process);
    // Read while it runs, because it stops when a pipe is full.
    let output = collect(process.stdout.take());
    let complaints = collect(process.stderr.take());
    if let Some(mut stdin) = process.stdin.take() {
        // A program that does not read this has not failed.
        let _ = stdin.write_all(input.as_bytes());
    }
    let status = wait(&mut process, patience).map_err(CallError::Broken)?;
    drop(group);
    let status = status.ok_or(CallError::Slow)?;
    let output = all(&output);
    if status.success() {
        return Ok(output);
    }
    Err(CallError::Refused(complaint(&output, &all(&complaints))))
}

/// Reads as long as there is something, and hands it over in pieces.
pub(crate) fn collect(source: Option<impl Read + Send + 'static>) -> Receiver<Vec<u8>> {
    let (sender, pieces) = mpsc::channel();
    if let Some(source) = source {
        let mut source = BufReader::new(source);
        thread::spawn(move || {
            while let Some(piece) = next(&mut source)
                && sender.send(piece).is_ok()
            {}
        });
    }
    pieces
}

fn next(source: &mut impl BufRead) -> Option<Vec<u8>> {
    let piece = source.fill_buf().ok()?.to_vec();
    source.consume(piece.len());
    (!piece.is_empty()).then_some(piece)
}

pub(crate) fn all(pieces: &Receiver<Vec<u8>>) -> Vec<u8> {
    let end = Instant::now() + LAST;
    let rest = || end.checked_duration_since(Instant::now());
    let pieces = std::iter::from_fn(|| pieces.recv_timeout(rest()?).ok());
    pieces.flatten().collect()
}

/// What a program says about its failure: Antigravity in JSON, and Codex in its last line.
pub(crate) fn complaint(output: &[u8], complaints: &[u8]) -> String {
    let answer: Option<Value> = serde_json::from_slice(output).ok();
    let error = answer.as_ref().and_then(|it| {
        it.get("error")
            .and_then(Value::as_str)
            .or_else(|| {
                (it.get("is_error")?.as_bool() == Some(true))
                    .then(|| it.get("result")?.as_str())
                    .flatten()
            })
            .map(str::trim)
            .filter(|text| !text.is_empty())
    });
    let text = String::from_utf8_lossy(complaints);
    let last = text
        .trim_end()
        .lines()
        .next_back()
        .filter(|line| !line.is_empty());
    error.or(last).unwrap_or("nothing about why").to_owned()
}

/// Waits for a program to end. One that takes longer than this is ended, and has no status.
pub(crate) fn wait(process: &mut Child, patience: Duration) -> io::Result<Option<ExitStatus>> {
    let deadline = Instant::now() + patience;
    loop {
        if let Some(status) = process.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            process.kill()?;
            process.wait()?;
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(5));
    }
}

impl fmt::Display for CallError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(reason) => write!(formatter, "said: {reason}"),
            Self::Slow => formatter.write_str("did not answer"),
            Self::Broken(error) => write!(formatter, "could not be reached: {error}"),
        }
    }
}

impl error::Error for CallError {}

/// Every request owns a process group, including any helpers the CLI starts.
pub(crate) struct Group(Pid);

impl Group {
    pub(crate) fn of(child: &Child) -> Self {
        Self(Pid::from_child(child))
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        let _ = kill_process_group(self.0, Signal::KILL);
    }
}

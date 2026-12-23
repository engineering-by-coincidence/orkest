//! Programs of a harness, which may refuse or hang.

use std::io::{Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};
use std::{error, fmt, io, thread};

use serde_json::Value;

/// How long a program may take that asks nobody else. The slowest one took 0.1 seconds in a test.
const PATIENCE: Duration = Duration::from_secs(3);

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
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut process = command.spawn().map_err(CallError::Broken)?;
    // Read while it runs, because it stops when a pipe is full.
    let output = collect(process.stdout.take());
    let complaints = collect(process.stderr.take());
    if let Some(mut stdin) = process.stdin.take() {
        // A program that does not read this has not failed.
        let _ = stdin.write_all(input.as_bytes());
    }
    let status = wait(&mut process, patience).map_err(CallError::Broken)?;
    let status = status.ok_or(CallError::Slow)?;
    let output = output.join().unwrap_or_default();
    if status.success() {
        return Ok(output);
    }
    let complaints = complaints.join().unwrap_or_default();
    Err(CallError::Refused(complaint(&output, &complaints)))
}

fn collect(source: Option<impl Read + Send + 'static>) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut source) = source {
            // What came before a failure is still worth something.
            let _ = source.read_to_end(&mut bytes);
        }
        bytes
    })
}

/// What a program says about its failure: Antigravity in JSON, and Codex in its last line.
fn complaint(output: &[u8], complaints: &[u8]) -> String {
    let answer: Option<Value> = serde_json::from_slice(output).ok();
    let error = answer.as_ref().and_then(|it| it.get("error")?.as_str());
    let text = String::from_utf8_lossy(complaints);
    let last = text.trim_end().lines().next_back();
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

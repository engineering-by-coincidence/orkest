//! Programs of a harness, which may refuse or hang.

use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};
use std::{error, fmt, io, thread};

use serde_json::Value;

/// How long a program may take. The slowest one took 0.1 seconds in a test.
const PATIENCE: Duration = Duration::from_secs(3);

/// Why a program did not do what it was asked for.
#[derive(Debug)]
pub enum CallError {
    /// It said no, and this is why.
    Refused(String),
    Slow,
    Broken(io::Error),
}

/// Runs a program to its end and returns what it wrote.
pub(crate) fn run(command: &mut Command) -> Result<Vec<u8>, CallError> {
    let command = command
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut process = command.spawn().map_err(CallError::Broken)?;
    let status = wait(&mut process, PATIENCE).map_err(CallError::Broken)?;
    let output = process.wait_with_output().map_err(CallError::Broken)?;
    match status {
        None => Err(CallError::Slow),
        Some(status) if status.success() => Ok(output.stdout),
        Some(_) => Err(CallError::Refused(complaint(&output))),
    }
}

/// What a program says about its failure: Antigravity in JSON, and Codex in its last line.
fn complaint(output: &Output) -> String {
    let answer: Option<Value> = serde_json::from_slice(&output.stdout).ok();
    let error = answer.as_ref().and_then(|it| it.get("error")?.as_str());
    let text = String::from_utf8_lossy(&output.stderr);
    let last = text.trim_end().lines().next_back();
    error.or(last).unwrap_or("it did not say why").to_owned()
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
            Self::Refused(reason) => write!(formatter, "its harness said: {reason}"),
            Self::Slow => formatter.write_str("its harness did not answer"),
            Self::Broken(error) => write!(formatter, "could not reach it: {error}"),
        }
    }
}

impl error::Error for CallError {}

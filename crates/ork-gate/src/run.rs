//! Running a command at low priority, with its output shown and kept.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::logs::Log;

/// How much a heavy command yields to everything else on the machine.
const NICENESS: &str = "10";

/// How long to wait for the rest of the output once the command has exited. A process it left in
/// the background can keep the output open for ever, and must not keep the gate shut.
const LAST_OUTPUT: Duration = Duration::from_secs(1);

/// Where the command's output is shown.
pub struct Streams {
    pub stdout: Box<dyn Write + Send>,
    pub stderr: Box<dyn Write + Send>,
}

/// Runs a command and waits for it. A command that does not exist ends with status 127.
pub fn run(
    command: &[OsString],
    variable: (&str, &str),
    log: Option<&Log>,
    streams: Streams,
) -> io::Result<ExitStatus> {
    let copy = || log.map(|log| log.file.try_clone()).transpose();
    let (stdout_log, stderr_log) = (copy()?, copy()?);
    let mut child = at_low_priority(command)
        .env(variable.0, variable.1)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let (done, finished) = mpsc::channel();
    let pumps = [
        child
            .stdout
            .take()
            .map(|source| pump(source, streams.stdout, stdout_log, done.clone())),
        child
            .stderr
            .take()
            .map(|source| pump(source, streams.stderr, stderr_log, done)),
    ];
    let status = child.wait()?;
    let deadline = Instant::now() + LAST_OUTPUT;
    for _ in pumps.iter().flatten() {
        let _ = finished.recv_timeout(deadline.saturating_duration_since(Instant::now()));
    }
    Ok(status)
}

/// Finds a command, takes assignments in front of it as a shell does, and reports a missing one as 127.
const ENV: &str = "/usr/bin/env";

/// Some sandboxes forbid a change of priority, and nice then complains on every run. So it is
/// tried first on a command that does nothing.
fn at_low_priority(command: &[OsString]) -> Command {
    let nice = || {
        let mut nice = Command::new("/usr/bin/nice");
        nice.args(["-n", NICENESS, ENV]);
        nice
    };
    let is_allowed = nice()
        .arg("true")
        .output()
        .is_ok_and(|trial| trial.status.success() && trial.stderr.is_empty());
    let mut runner = if is_allowed {
        nice()
    } else {
        Command::new(ENV)
    };
    runner.args(command);
    runner
}

/// Copies output as it comes. It keeps reading after the terminal has gone away, so that the
/// command can finish and the log is complete.
fn pump(
    mut source: impl Read + Send + 'static,
    mut terminal: Box<dyn Write + Send>,
    mut log: Option<File>,
    done: Sender<()>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut buffer = vec![0; 64 * 1024];
        while let Ok(count @ 1..) = source.read(&mut buffer) {
            let chunk = buffer.get(..count).unwrap_or_default();
            let _ = terminal.write_all(chunk).and_then(|()| terminal.flush());
            if let Some(log) = &mut log {
                let _ = log.write_all(chunk);
            }
        }
        let _ = done.send(());
    })
}

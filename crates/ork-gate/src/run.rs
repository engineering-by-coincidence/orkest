//! Running a command at low priority, with its output shown and kept.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, PipeWriter, Read, Write};
use std::process::{Command, ExitStatus};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::Turn;
use crate::logs::Log;

/// How much a heavy command yields to everything else on the machine.
const NICENESS: &str = "10";

/// How long to wait for more output, all in all, once the command has ended. A process it left in
/// the background can keep the output open for ever.
const LAST_WAIT: Duration = Duration::from_secs(1);

/// How much to pass on then at most, because such a process can also write all the time. The command
/// itself has left less: a pipe holds 64 KB, and on Linux up to 1 MB if a program asks for it.
const LAST_BYTES: usize = 2 * 1024 * 1024;

/// Where the command's output is shown.
pub struct Streams {
    pub stdout: Box<dyn Write + Send>,
    /// None if it is the same place. Then one pipe takes both, which keeps their lines in order.
    pub stderr: Option<Box<dyn Write + Send>>,
}

/// What a pump hears.
enum News {
    Output(Vec<u8>),
    /// The command has ended.
    End,
}

/// What tells a pump the news, and the thread to wait for.
type Pump = (SyncSender<News>, JoinHandle<()>);

/// Runs a command and waits for it. A command that does not exist ends with status 127. The turn
/// ends with the command, because whoever reads its output can take any time.
pub fn run(
    command: &[OsString],
    variable: (&str, &str),
    mut turn: Option<Turn>,
    log: Option<&Log>,
    streams: Streams,
) -> io::Result<ExitStatus> {
    let (stdout, first) = pump(streams.stdout, log)?;
    let mut pumps = vec![first];
    let stderr = if let Some(terminal) = streams.stderr {
        let (stderr, second) = pump(terminal, log)?;
        pumps.push(second);
        stderr
    } else {
        stdout.try_clone()?
    };
    // This takes both pipes with it. The output does not end while one is open for writing here.
    let start = Instant::now();
    let mut child = at_low_priority(command)
        .env(variable.0, variable.1)
        .stdout(stdout)
        .stderr(stderr)
        .spawn()?;
    if let Some(turn) = &mut turn {
        turn.watch(&child);
    }
    let status = child.wait()?;
    let elapsed = start.elapsed();
    let finished = std::time::SystemTime::now();
    let measurement = turn.as_mut().and_then(|turn| turn.measurement.take());
    drop(turn);
    if let Some(measurement) = measurement {
        measurement.finish(finished, elapsed, status.success());
    }
    let (senders, threads): (Vec<_>, Vec<_>) = pumps.into_iter().unzip();
    for sender in senders {
        // One pump can be busy with a slow reader for long. The other one has to hear this at once.
        thread::spawn(move || sender.send(News::End));
    }
    for thread in threads {
        let _ = thread.join();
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

/// Passes on what is written to a pipe, until it hears that the command has ended and nothing is left.
/// Reading has a thread of its own, because it can wait for ever.
fn pump(terminal: Box<dyn Write + Send>, log: Option<&Log>) -> io::Result<(PipeWriter, Pump)> {
    let log = log.map(|log| log.file.try_clone()).transpose()?;
    let (mut source, sink) = io::pipe()?;
    // This holds nothing, so that a slow reader slows the command down as it would without ork.
    let (sender, news) = mpsc::sync_channel(0);
    let output = sender.clone();
    thread::spawn(move || {
        let mut buffer = vec![0; 64 * 1024];
        while let Ok(count @ 1..) = source.read(&mut buffer) {
            let chunk = buffer.get(..count).unwrap_or_default();
            if output.send(News::Output(chunk.to_vec())).is_err() {
                break;
            }
        }
    });
    let thread = thread::spawn(move || pass_on(&news, terminal, log));
    Ok((sink, (sender, thread)))
}

/// Writes output to the log and then to the terminal, which can take any time. It goes on after the
/// terminal has gone away, so that the command can finish and the log is complete.
fn pass_on(news: &Receiver<News>, mut terminal: Box<dyn Write + Send>, mut log: Option<File>) {
    let mut write = |chunk: &[u8]| {
        if let Some(log) = &mut log {
            let _ = log.write_all(chunk);
        }
        let _ = terminal.write_all(chunk).and_then(|()| terminal.flush());
    };
    while let Ok(News::Output(chunk)) = news.recv() {
        write(&chunk);
    }
    let (mut wait, mut bytes) = (LAST_WAIT, LAST_BYTES);
    while bytes > 0 {
        let start = Instant::now();
        let Ok(News::Output(chunk)) = news.recv_timeout(wait) else {
            break;
        };
        wait = wait.saturating_sub(start.elapsed());
        bytes = bytes.saturating_sub(chunk.len());
        write(&chunk);
    }
}

//! Running a worker to its end, and writing down what it reports.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use ork_harness::{Launcher, News, Stream, Turn};
use rustix::process::{Pid, Signal, kill_process};

use crate::{COMPLAINTS, LOG, Run, VARIABLE};

/// How often to look at a worker that has nothing to report.
const PAUSE: Duration = Duration::from_millis(100);

/// How long a worker that has closed its output gets to end by itself.
const LAST: Duration = Duration::from_secs(5);

/// What ends a worker, and how long to wait after each. The first one is what a user would send. It
/// lets the worker end its own commands, which took up to three seconds in a test.
const SIGNALS: [(Signal, Duration); 3] = [
    (Signal::INT, Duration::from_secs(10)),
    (Signal::TERM, Duration::from_secs(3)),
    (Signal::KILL, Duration::from_secs(3)),
];

/// What ends a worker when this process is killed, because not every CLI notices that. Only this
/// process holds the input of it open.
const WATCH: &str = r#"read -r _; kill -INT "$0""#;

/// How many lines a worker's complaint can have.
const LINES: usize = 5;

impl Run {
    /// Lets the worker do one turn, for so long at most. Returns its answer. If there is none, the
    /// record says why.
    pub fn work(
        &mut self,
        launcher: &Launcher,
        text: &str,
        limit: Duration,
    ) -> io::Result<Option<String>> {
        let order = &self.record.order;
        let turn = Turn {
            model: &order.model,
            effort: order.effort.as_deref(),
            session: order.session.as_deref(),
            text,
        };
        let (mut command, input) = launcher.turn(&turn).ok_or(io::ErrorKind::Unsupported)?;
        let log = File::create(self.directory.join(LOG))?;
        let mut child = command
            .current_dir(&order.directory)
            .env("PWD", &order.directory)
            .env(VARIABLE, self.record.id.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(File::create(self.directory.join(COMPLAINTS))?)
            .spawn()?;
        let mut watch = watch(&child)?;
        feed(child.stdin.take(), input);
        let lines = lines(child.stdout.take());
        let mut stream = Stream::new(launcher.worker);
        let is_late = self.listen(&mut child, &lines, &mut stream, log, limit)?;
        let _ = watch.kill().and_then(|()| watch.wait());
        let outcome = stream.finish().map_err(|reason| match reason {
            _ if is_late => "its time was up".to_owned(),
            Some(reason) => reason,
            None => self.complaint(),
        });
        Ok(self.end(outcome))
    }

    /// Writes down what the worker reports, until it has ended. True when that took too long.
    fn listen(
        &mut self,
        child: &mut Child,
        lines: &Receiver<String>,
        stream: &mut Stream,
        mut log: File,
        limit: Duration,
    ) -> io::Result<bool> {
        let mut is_late = false;
        let mut has_ended = false;
        loop {
            match lines.recv_timeout(PAUSE) {
                Ok(line) => self.note(&line, stream, &mut log),
                // A process that it has left behind can keep the output open for ever.
                Err(RecvTimeoutError::Timeout) if has_ended => break,
                Err(RecvTimeoutError::Timeout) => has_ended = child.try_wait()?.is_some(),
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if !is_late && !has_ended && self.begun.elapsed() >= limit {
                is_late = true;
                stop(child)?;
            }
        }
        if !has_ended_within(child, LAST)? {
            stop(child)?;
        }
        Ok(is_late)
    }

    fn note(&mut self, line: &str, stream: &mut Stream, log: &mut File) {
        let news = stream.read(line);
        for it in &news {
            let entry = entry(self.begun.elapsed().as_secs(), it);
            // This is for those who look on, and no reason to stop the work.
            let _ = log.write_all(entry.as_bytes());
        }
        // Now there is something to go on with, even if this process is killed.
        let session = stream.session().filter(|_| !news.is_empty());
        if session.is_some() && session != self.record.order.session.as_deref() {
            self.record.order.session = session.map(str::to_owned);
            let _ = self.save();
        }
    }

    /// What the CLI wrote to its standard error, as far as it is of use.
    fn complaint(&self) -> String {
        let text = fs::read(self.directory.join(COMPLAINTS)).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        let mut lines: Vec<&str> = text.trim().lines().rev().take(LINES).collect();
        lines.reverse();
        match lines[..] {
            [] => "it ended without a word".to_owned(),
            _ => lines.join("\n"),
        }
    }

    /// Notes how it went. The answer matters more than the note, so a failure here is not reported.
    fn end(&mut self, outcome: Result<String, String>) -> Option<String> {
        self.record.seconds = Some(self.begun.elapsed().as_secs());
        let answer = match outcome {
            Ok(answer) => {
                let _ = fs::write(self.answer(), &answer);
                Some(answer)
            }
            Err(reason) => {
                self.record.failure = Some(reason);
                None
            }
        };
        let _ = self.save();
        answer
    }
}

fn watch(child: &Child) -> io::Result<Child> {
    Command::new("/bin/sh")
        .args(["-c", WATCH, &child.id().to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

/// Writes the input beside the reading of the output, because either pipe can be full.
fn feed(stdin: Option<ChildStdin>, input: String) {
    if let Some(mut stdin) = stdin {
        // A worker that does not read all of it has its reasons, and says them.
        thread::spawn(move || stdin.write_all(input.as_bytes()));
    }
}

fn lines(stdout: Option<ChildStdout>) -> Receiver<String> {
    let (sender, receiver) = mpsc::channel();
    if let Some(stdout) = stdout {
        thread::spawn(move || {
            let lines = BufReader::new(stdout).split(b'\n');
            let lines = lines.map_while(Result::ok);
            let mut lines = lines.map(|line| String::from_utf8_lossy(&line).into_owned());
            lines.try_for_each(|line| sender.send(line))
        });
    }
    receiver
}

/// An entry of the log: the minutes and seconds since the start, and what happened.
fn entry(seconds: u64, news: &News) -> String {
    let time = format!("{}:{:02}", seconds / 60, seconds % 60);
    let text = match news {
        News::Said(text) => text.trim().to_owned(),
        News::Did(call) => format!("- {call}"),
        News::Failed(reason) => format!("! {reason}"),
    };
    let mut lines = text.lines();
    let first = lines.next().unwrap_or_default();
    let others = lines.map(|line| match line {
        "" => "\n".to_owned(),
        _ => format!("\n      {line}"),
    });
    format!("{time:>5} {first}{}\n", others.collect::<String>())
}

/// Ends a worker that is still running.
fn stop(child: &mut Child) -> io::Result<()> {
    for (signal, patience) in SIGNALS {
        // It may be about to end anyway.
        let _ = kill_process(Pid::from_child(child), signal);
        if has_ended_within(child, patience)? {
            break;
        }
    }
    Ok(())
}

fn has_ended_within(child: &mut Child, patience: Duration) -> io::Result<bool> {
    let deadline = Instant::now() + patience;
    while child.try_wait()?.is_none() {
        if Instant::now() >= deadline {
            return Ok(false);
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use ork_harness::News;

    use super::entry;

    #[test]
    fn an_entry_of_the_log_has_its_time_in_front() {
        let said = News::Said("First.\n\nSecond.\n".to_owned());
        assert_eq!(entry(5, &said), " 0:05 First.\n\n      Second.\n");
        let did = News::Did("Read a.txt".to_owned());
        assert_eq!(entry(754, &did), "12:34 - Read a.txt\n");
    }
}

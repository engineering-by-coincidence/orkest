//! Running a worker to its end, and writing down what it reports.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ork_harness::{Launcher, News, Stream, Turn};
use rustix::process::{Pid, Signal, kill_process};

use crate::credits::CreditStop;
use crate::events;
use crate::{
    ADDITION, ANSWER, COMPLAINTS, Event, Kind, PAUSE, Run, RunError, TAKEN, VARIABLE, What,
};

/// How long a worker that has closed its output gets to end by itself.
const LAST: Duration = Duration::from_secs(5);

/// How long to read on when it has ended. All of its output is there by then, but something that it
/// left behind can write for ever, or keep the output open.
const REST: Duration = Duration::from_secs(1);

/// What ends a worker, and how long to wait after each. The first one is what a user would send. It
/// lets the worker end its own commands, which took up to three seconds in a test.
const SIGNALS: [(Signal, Duration); 3] = [
    (Signal::INT, Duration::from_secs(10)),
    (Signal::TERM, Duration::from_secs(3)),
    (Signal::KILL, Duration::from_secs(3)),
];

/// What ends a worker when this process is killed, because not every CLI notices that. Only this
/// process holds the input of it open. The signals and their times are those above, because a worker
/// ignores the first one if a shell started this process in the background.
const WATCH: &str = r#"
read -r _
seconds=0
while kill -0 "$0" && [ "$seconds" -lt 16 ]; do
    case $seconds in
        0) kill -INT "$0" ;;
        10) kill -TERM "$0" ;;
        13) kill -KILL "$0" ;;
    esac
    /bin/sleep 1 >/dev/null
    seconds=$((seconds + 1))
done"#;

/// How many lines a worker's complaint can have.
const LINES: usize = 5;

/// How often a worker is sent back to work after its CLI has given up.
const MOST_RETURNS: usize = 10;

/// Why a turn was stopped before its worker ended by itself.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Stop {
    TimeUp,
    Credits,
    UnwatchedCredits,
    NoCreditLimits,
}

struct WatchGuard(Child);

impl Drop for WatchGuard {
    fn drop(&mut self) {
        let _ = self.0.kill().and_then(|()| self.0.wait());
    }
}

/// How a turn of a worker ended.
struct End {
    /// Its answer, or why there is none.
    outcome: Result<String, String>,
    /// What someone wants to tell it next.
    addition: Option<String>,
    /// True when its CLI gave up because something was refused.
    gave_up: bool,
}

impl Run {
    /// Lets the worker do what it is told, for so long at most, and tells it more if someone wants
    /// that, in the words that `addition` puts around it. When its CLI gives up because of a refusal,
    /// it is sent back to work with the other text. Returns its answer. If there is none, the record
    /// says why.
    pub fn work(
        &mut self,
        launcher: &Launcher,
        text: &str,
        after_refusal: &str,
        addition: fn(&str) -> String,
        limit: Duration,
    ) -> Result<Option<String>, RunError> {
        let mut text = text.to_owned();
        let mut returns = 0;
        let mut from_addition = false;
        loop {
            let turn = self.turn(launcher, &text, limit, from_addition);
            let turn = turn.map_err(RunError::Start).inspect_err(|error| {
                self.end(Err(error.to_string()));
            });
            let end = turn?;
            from_addition = end.addition.is_some();
            let told = match end.addition {
                Some(added) => {
                    text = addition(&added);
                    added
                }
                None if end.gave_up && returns < MOST_RETURNS => {
                    returns += 1;
                    after_refusal.clone_into(&mut text);
                    text.clone()
                }
                None => return Ok(self.end(end.outcome)),
            };
            self.log(&format!("> {text}"), What::Told(told));
        }
    }

    /// Lets the worker do one turn.
    fn turn(
        &mut self,
        launcher: &Launcher,
        text: &str,
        limit: Duration,
        from_addition: bool,
    ) -> io::Result<End> {
        let order = &self.record.order;
        let turn = Turn {
            may_write: order.kind == Kind::Run,
            may_search: order.kind == Kind::Consult && order.web,
            model: &order.model,
            effort: order.effort.as_deref(),
            session: order.session.as_deref(),
            text,
        };
        let (mut command, input) = launcher.turn(&turn);
        let mut child = command
            .current_dir(&order.directory)
            .env("PWD", &order.directory)
            .env(VARIABLE, self.record.id.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(File::create(self.directory.join(COMPLAINTS))?)
            .spawn()?;
        let watch = WatchGuard(watch(&child, &self.lock)?);
        feed(child.stdin.take(), input);
        let lines = lines(child.stdout.take());
        let mut stream = Stream::new(launcher.worker);
        let (mut stopped, mut claimed) =
            self.listen(&mut child, &lines, &mut stream, limit, from_addition)?;
        drop(watch);
        let session = stream.session_id().or(self.record.order.session.as_deref());
        if stopped != Some(Stop::Credits)
            && self
                .credits_watch
                .as_mut()
                .is_some_and(|w| w.check_final(session))
        {
            stopped = Some(Stop::Credits);
        }
        let can_go_on = stopped.is_none() && stream.session().is_some();
        if can_go_on && claimed.is_none() && !self.directory.join(TAKEN).exists() {
            claimed = self.claim_addition();
        }
        let addition = can_go_on.then_some(claimed).flatten();
        let gave_up = can_go_on && stream.gave_up();
        let outcome = self.outcome(stream, stopped);
        Ok(End {
            outcome,
            addition,
            gave_up,
        })
    }

    fn outcome(&self, stream: Stream, stopped: Option<Stop>) -> Result<String, String> {
        match stopped {
            Some(Stop::Credits) => return Err("it began to spend credits".to_owned()),
            Some(Stop::UnwatchedCredits) => {
                return Err("could not read its quota or find a readable session log".to_owned());
            }
            Some(Stop::NoCreditLimits) => {
                return Err(
                    "could not read its quota, and its session log reported no rate limits"
                        .to_owned(),
                );
            }
            _ => {}
        }
        stream.finish().map_err(|reason| {
            if stopped == Some(Stop::TimeUp) {
                return "its time was up".to_owned();
            }
            let reason = reason.or_else(|| self.complaint());
            reason.unwrap_or_else(|| "it ended without a word".to_owned())
        })
    }

    /// Writes down what the worker reports, until it has ended. Stops it when someone wants to tell it
    /// something, when it begins to spend credits, or when it takes too long.
    fn listen(
        &mut self,
        child: &mut Child,
        lines: &Receiver<String>,
        stream: &mut Stream,
        limit: Duration,
        mut pending_taken: bool,
    ) -> io::Result<(Option<Stop>, Option<String>)> {
        let mut stopped = None;
        let mut claimed = None;
        let mut end: Option<Instant> = None;
        while end.is_none_or(|end| end.elapsed() < REST) {
            if stopped == Some(Stop::TimeUp) && stream.has_answer() {
                // It can report an error because it was stopped. That does not take its answer back.
                break;
            }
            match lines.recv_timeout(PAUSE) {
                Ok(line) => self.note(&line, stream, &mut pending_taken),
                Err(RecvTimeoutError::Timeout) if end.is_none() => {}
                Err(_) => break,
            }
            end = end.or(child.try_wait()?.map(|_| Instant::now()));
            if end.is_some() {
                continue;
            }
            stopped = self.stop_reason(stream, limit);
            if stopped.is_none() && !pending_taken && stream.session().is_some() {
                claimed = self.claim_addition();
            }
            if stopped.is_some() || claimed.is_some() {
                stop(child)?;
                end = Some(Instant::now());
            }
        }
        if !has_ended_within(child, LAST)? {
            stop(child)?;
        }
        Ok((stopped, claimed))
    }

    fn stop_reason(&mut self, stream: &Stream, limit: Duration) -> Option<Stop> {
        let session = stream.session_id().or(self.record.order.session.as_deref());
        if let Some(stop) = self.credits_watch.as_mut().and_then(|it| it.poll(session)) {
            return Some(match stop {
                CreditStop::Spent => Stop::Credits,
                CreditStop::NoLog => Stop::UnwatchedCredits,
                CreditStop::NoLimits => Stop::NoCreditLimits,
            });
        }
        (self.begun.elapsed() >= limit).then_some(Stop::TimeUp)
    }

    fn note(&mut self, line: &str, stream: &mut Stream, pending_taken: &mut bool) {
        for it in stream.read(line) {
            // A CLI can also say hello, fail and end. Then the text was not taken.
            if !matches!(it, News::Failed(_)) && std::mem::take(pending_taken) {
                let _ = fs::remove_file(self.directory.join(TAKEN));
            }
            let (line, what) = match it {
                News::Thought(text) => {
                    let text = text.trim().to_owned();
                    (format!("thinking: {text}"), What::Thought(text))
                }
                News::Said(text) => {
                    let text = text.trim().to_owned();
                    (text.clone(), What::Said(text))
                }
                News::Did(call) => (format!("- {call}"), What::Did(call)),
                News::Failed(reason) => (format!("! {reason}"), What::Failed(reason)),
            };
            self.log(&line, what);
        }
        // Now there is something to go on with, even if this process is killed.
        let session = stream.session();
        if session.is_some() && session != self.record.order.session.as_deref() {
            self.record.order.session = session.map(str::to_owned);
            let _ = self.save();
        }
    }

    /// Atomically claims `addition.md` as `addition.taken` and reads its text into memory.
    fn claim_addition(&mut self) -> Option<String> {
        let (from, to) = (self.directory.join(ADDITION), self.directory.join(TAKEN));
        match fs::rename(&from, &to) {
            Ok(()) => {
                self.rename_failed = false;
                fs::read_to_string(&to).ok()
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => {
                if !self.rename_failed {
                    let reason = format!("could not claim {ADDITION}: {e}");
                    self.log(&format!("! {reason}"), What::Failed(reason));
                    self.rename_failed = true;
                }
                None
            }
        }
    }

    /// Writes down what happened, as text and with its kind. This is for those who look on, so a
    /// failure is no reason to stop the work.
    fn log(&mut self, text: &str, what: What) {
        let seconds = self.begun.elapsed().as_secs();
        let _ = self.log.write_all(entry(seconds, text).as_bytes());
        // By the same clock as the gate, which writes here too.
        let at = SystemTime::now().duration_since(UNIX_EPOCH);
        let at = at.map_or(self.record.started, |it| it.as_secs());
        let _ = events::add(&self.events, &Event { at, what });
    }

    /// What the CLI wrote to its standard error, as far as it is of use.
    pub fn complaint(&self) -> Option<String> {
        let text = fs::read(self.directory.join(COMPLAINTS)).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        let mut lines: Vec<&str> = text.trim().lines().rev().take(LINES).collect();
        lines.reverse();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// Notes how it went. The answer matters more than the note, so a failure here is not reported.
    fn end(&mut self, outcome: Result<String, String>) -> Option<String> {
        self.record.seconds = Some(self.begun.elapsed().as_secs());
        let answer = match outcome {
            Ok(answer) => {
                let _ = fs::write(self.directory.join(ANSWER), &answer);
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

fn watch(child: &Child, lock: &File) -> io::Result<Child> {
    Command::new("/bin/sh")
        .args(["-c", WATCH, &child.id().to_string()])
        .stdin(Stdio::piped())
        .stdout(lock.try_clone()?)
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
fn entry(seconds: u64, text: &str) -> String {
    let time = format!("{}:{:02}", seconds / 60, seconds % 60);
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
        if child.try_wait()?.is_some() {
            break;
        }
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
    use super::entry;

    #[test]
    fn an_entry_of_the_log_has_its_time_in_front() {
        assert_eq!(
            entry(5, "First.\n\nSecond."),
            " 0:05 First.\n\n      Second.\n"
        );
        assert_eq!(entry(754, "- Read a.txt"), "12:34 - Read a.txt\n");
    }
}

//! What happened in a run, told so that a person can take it in at a glance.
//!
//! The owner of a run writes each event down with its kind, and the gate adds the jobs that the
//! worker started. This module only reads them. It states as confirmed what the run or the gate
//! established, and keeps that apart from what the worker says about itself.

mod looks;
mod points;
mod speech;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

use self::looks::{is_pause, is_quiet, is_routine};
use self::points::Points;
use self::speech::{Speech, cut};

/// How many lines the activity has at most. Beyond that the oldest uses of tools go first, because
/// the raw log has them as well.
const MOST_ROWS: usize = 10_000;

/// How many different calls a worker that waits goes through before it begins again, at most.
const MOST_LOOKS: usize = 6;

/// How many commands can be in the gate for a run, as far as this keeps track. One whose gate was
/// killed is never over.
const MOST_JOBS: usize = 50;

/// One thing that happened in a run.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Event {
    /// In seconds since 1970.
    pub at: u64,
    #[serde(flatten)]
    pub what: What,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum What {
    Thought(String),
    /// What the worker says to whoever looks on.
    Said(String),
    /// It uses a tool.
    Did(String),
    /// A tool refused, or did not work.
    Failed(String),
    /// What the worker was told while it worked.
    Told(String),
    /// A command that the worker put into the gate.
    Job(Job),
}

/// A step of one command in the gate. The process id of its `ork gate` tells two apart.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Job {
    pub pid: u32,
    /// The tool and what it does. Its other arguments can hold a secret, so nobody writes them down.
    pub command: String,
    /// A number made of the whole command and its directory. A command that passes says nothing about
    /// another one with the same name.
    pub check: u64,
    pub step: Step,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    Queued,
    Started,
    Passed,
    Failed,
    /// It never ran.
    Deferred,
}

/// What the gate says right now about a job of this run. One that is over is not in there.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Live {
    pub pid: u32,
    /// Why it waits. Nothing while it runs.
    pub waits_for: Option<String>,
}

/// How a run stands, by its record and its lock alone.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Standing {
    GoesOn,
    Answered,
    Failed(String),
    /// It was stopped from outside, so nobody wrote down how it ended.
    Stopped,
}

/// The first thing that someone sees of a run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Overview {
    pub state: State,
    /// When that state began. For a run that is over, this is when it was last heard of.
    pub since: u64,
    /// The last thing that the worker said to those who look on.
    pub latest: Option<Note>,
    /// What it has thought since, for some say there how far they are. Nothing once the run is over.
    pub thought: Option<Note>,
    /// What stops the worker, in its own words, until something shows that it is over.
    pub blocker: Option<Note>,
    /// What the worker said it does next. Nothing once the run is over.
    pub next: Option<Note>,
    /// The tool that failed, as long as the worker has said and done nothing since. A command that
    /// the gate saw fail is among the points. Nothing once the run is over, for its end makes the
    /// tool fail that the worker had going.
    pub trouble: Option<Note>,
    /// The commands that the gate did not see the end of, or that never got their turn. Only for a run
    /// that is over, because until then they can still end or be tried again.
    pub unfinished: Vec<String>,
    /// Milestones and checks, the oldest first.
    pub points: Vec<Point>,
    /// How many earlier points were left out.
    pub earlier: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum State {
    Working,
    /// A command of this run waits in the gate.
    Queued {
        command: String,
        reason: String,
    },
    /// A command of this run is inside the gate.
    Checking {
        command: String,
    },
    Answered,
    Failed(String),
    Stopped,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Note {
    pub at: u64,
    pub text: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Point {
    pub at: u64,
    pub mark: Mark,
    /// What the worker said, or the command that the gate ran.
    pub text: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mark {
    /// The worker says so.
    Reported,
    /// The gate saw this command succeed.
    Passed,
    /// The gate saw this command fail, and has not seen it succeed since.
    Failed,
}

/// A line of the activity. Checks that say the same one after another share a line.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Row {
    pub from: u64,
    /// When the last one of them happened.
    pub to: u64,
    pub count: usize,
    pub what: What,
}

/// Takes in the events of a run as they come, and tells what they amount to. All that takes time
/// happens when an event comes in, so an overview costs the same for a long run as for a short one.
#[derive(Debug, Default)]
pub struct Story {
    rows: Vec<Row>,
    points: Points,
    latest: Option<Note>,
    thought: Option<Note>,
    /// What the worker said last, if that is what stops it. Once the run is over there is no
    /// blocker any more, and nothing else would show that it ended like this.
    last_words: Option<Note>,
    blocker: Option<Note>,
    next: Option<Note>,
    trouble: Option<Note>,
    /// True right after the gate saw a command fail. The tool that ran it says so as well.
    has_just_failed: bool,
    /// The commands in the gate that are not over as far as anyone has written down.
    jobs: Vec<Pending>,
    /// When the gate last wrote something down.
    last_step: Option<u64>,
    last_event: Option<u64>,
}

/// A command that waits in the gate or runs in it, unless its gate was killed, or that never got its
/// turn.
#[derive(Debug)]
struct Pending {
    job: Job,
    since: u64,
}

impl Story {
    pub fn add(&mut self, event: Event) {
        let Event { at, what } = event;
        self.last_event = self.last_event.max(Some(at));
        match &what {
            What::Thought(text) => {
                self.thought = note(at, std::slice::from_ref(text)).or(self.thought.take());
                return;
            }
            What::Said(text) => self.hear(at, text),
            What::Did(_) => self.trouble = None,
            What::Failed(reason) if !self.has_just_failed => {
                let text = cut(reason);
                self.trouble = Some(Note { at, text });
            }
            What::Told(_) | What::Failed(_) => {}
            What::Job(job) => self.note_step(at, job),
        }
        self.has_just_failed = matches!(&what, What::Job(job) if job.step == Step::Failed);
        self.show(at, what);
    }

    /// The activity, the oldest first, without thoughts.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The last thing that the worker calls done, or the last command that the gate saw the end of.
    pub fn milestone(&self) -> Option<&Point> {
        self.points.newest()
    }

    /// What there is to say about a run that began at `started`, while the gate says `live`.
    pub fn overview(&self, standing: &Standing, started: u64, live: &[Live]) -> Overview {
        let end = match standing {
            Standing::GoesOn => None,
            Standing::Answered => Some(State::Answered),
            Standing::Failed(reason) => Some(State::Failed(reason.clone())),
            Standing::Stopped => Some(State::Stopped),
        };
        let is_over = end.is_some();
        let (state, since) = match end {
            Some(end) => (end, self.last_event.unwrap_or(started)),
            None => self
                .in_the_gate(live)
                .unwrap_or((State::Working, self.last_step.unwrap_or(started))),
        };
        let last_words = self.last_words.as_ref().filter(|_| is_over);
        let jobs = self.jobs.iter().filter(|_| is_over);
        let mut unfinished: Vec<_> = jobs.map(|it| it.job.command.clone()).collect();
        unfinished.dedup();
        let (points, earlier) = self.points.shown();
        Overview {
            state,
            since,
            latest: last_words.or(self.latest.as_ref()).cloned(),
            thought: self.thought.clone().filter(|_| !is_over),
            blocker: self.blocker.clone().filter(|_| !is_over),
            next: self.next.clone().filter(|_| !is_over),
            trouble: self.trouble.clone().filter(|_| !is_over),
            unfinished,
            points,
            earlier,
        }
    }

    /// The command of this run that the gate says is there now, the one that waits before others.
    /// What was written down about a command proves nothing by itself, because a gate that is
    /// killed leaves it like that.
    fn in_the_gate(&self, live: &[Live]) -> Option<(State, u64)> {
        let there = |it: &Pending| {
            let is_in_it = it.job.step != Step::Deferred;
            live.iter().find(|live| is_in_it && live.pid == it.job.pid)
        };
        let waiting = self.jobs.iter().find_map(|it| {
            let state = State::Queued {
                command: it.job.command.clone(),
                reason: there(it)?.waits_for.clone()?,
            };
            Some((state, it.since))
        });
        waiting.or_else(|| {
            let it = self.jobs.iter().find(|it| there(it).is_some())?;
            let command = it.job.command.clone();
            Some((State::Checking { command }, it.since))
        })
    }

    fn hear(&mut self, at: u64, text: &str) {
        let speech = Speech::read(text);
        (self.trouble, self.thought) = (None, None);
        if speech.done.as_ref().is_some_and(|done| !done.is_empty()) {
            self.blocker = None;
        }
        self.last_words = None;
        if let Some(blocked) = &speech.blocked {
            self.blocker = note(at, blocked);
            self.last_words = self.blocker.as_ref().map(|blocker| {
                let text = speech.text.as_deref().unwrap_or_default();
                let text = format!("{text}\nBlocked: {}", blocker.text);
                let text = text.trim_start().to_owned();
                Note { at, text }
            });
        }
        if let Some(next) = &speech.next {
            self.next = note(at, next);
        }
        self.points.hear(at, &speech);
        let marks = speech.marks();
        if let Some(text) = speech.text.or(marks) {
            self.latest = Some(Note { at, text });
        }
    }

    fn note_step(&mut self, at: u64, job: &Job) {
        self.last_step = Some(at);
        let is_over = matches!(job.step, Step::Passed | Step::Failed);
        // One that gets its turn now makes up for the same one that never got it, or was killed.
        self.jobs.retain(|it| {
            let is_settled = is_over || it.job.step == Step::Deferred;
            it.job.pid != job.pid && !(is_settled && it.job.check == job.check)
        });
        match job.step {
            Step::Queued | Step::Started | Step::Deferred => {
                if self.jobs.len() >= MOST_JOBS {
                    self.jobs.remove(0);
                }
                let job = job.clone();
                self.jobs.push(Pending { job, since: at });
            }
            // Another command that passes does not show that what stopped the worker is over.
            Step::Passed if self.points.passed(at, job) => {
                (self.blocker, self.last_words) = (None, None);
            }
            Step::Passed => {}
            Step::Failed => self.points.failed(at, job),
        }
    }

    fn show(&mut self, at: u64, what: What) {
        if let What::Did(call) = &what
            && let Some(row) = self.rows.last_mut()
            && let What::Did(before) = &row.what
            && (call == before || is_routine(call) && is_routine(before))
        {
            row.count += 1;
            row.to = row.to.max(at);
            // What was looked at says more than the pause before the next look.
            if !is_pause(call) {
                row.what = what;
            }
            return;
        }
        if let What::Did(call) = &what
            && let Some(row) = self.same_look(call)
        {
            row.count += 1;
            row.to = row.to.max(at);
            return;
        }
        if self.rows.len() >= MOST_ROWS {
            self.make_room();
        }
        self.rows.push(Row {
            from: at,
            to: at,
            count: 1,
            what,
        });
    }

    /// The line of the same call a little earlier, if the worker has only looked at things since.
    fn same_look(&mut self, call: &str) -> Option<&mut Row> {
        let last = self.rows.iter_mut().rev().take(MOST_LOOKS);
        let mut looks = last.take_while(|row| match &row.what {
            What::Did(before) => is_quiet(before),
            _ => false,
        });
        looks.find(|row| matches!(&row.what, What::Did(before) if before == call))
    }

    /// Drops a quarter of the activity, so that this is seldom necessary.
    fn make_room(&mut self) {
        let mut excess = MOST_ROWS / 4;
        self.rows.retain(|row| {
            let goes = excess > 0 && matches!(row.what, What::Did(_));
            excess -= usize::from(goes);
            !goes
        });
        self.rows.drain(..excess.min(self.rows.len()));
    }
}

/// Nothing when the worker says that there is nothing.
fn note(at: u64, texts: &[String]) -> Option<Note> {
    let text = cut(&texts.join("; "));
    (!text.is_empty()).then_some(Note { at, text })
}

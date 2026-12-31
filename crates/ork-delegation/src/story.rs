//! What happened in a run, told so that a person can take it in at a glance.
//!
//! The owner of a run writes each event down with its kind, and the gate adds the jobs that the
//! worker started. This module only reads them. It states as confirmed what the run or the gate
//! established, and keeps that apart from what the worker says about itself.

use serde::{Deserialize, Serialize};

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
    pub command: String,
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
    /// When that state began.
    pub since: u64,
    /// The last thing that the worker said to those who look on.
    pub latest: Option<Note>,
    /// What stops the worker, in its own words, until something shows that it is over.
    pub blocker: Option<Note>,
    /// What the worker said it does next. Nothing once the run is over.
    pub next: Option<Note>,
    /// The last tool that failed, as long as the worker has said nothing since.
    pub trouble: Option<Note>,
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

/// Takes in the events of a run as they come, and tells what they amount to.
#[derive(Debug, Default)]
pub struct Story {
    rows: Vec<Row>,
}

impl Story {
    pub fn add(&mut self, event: Event) {
        self.rows.push(Row {
            from: event.at,
            to: event.at,
            count: 1,
            what: event.what,
        });
    }

    /// The activity, the oldest first, without thoughts.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// What there is to say about a run that began at `started`, while the gate says `live`.
    pub fn overview(&self, standing: &Standing, started: u64, live: &[Live]) -> Overview {
        let _ = live;
        Overview {
            state: match standing {
                Standing::GoesOn => State::Working,
                Standing::Answered => State::Answered,
                Standing::Failed(reason) => State::Failed(reason.clone()),
                Standing::Stopped => State::Stopped,
            },
            since: started,
            latest: None,
            blocker: None,
            next: None,
            trouble: None,
            points: Vec::new(),
            earlier: 0,
        }
    }
}

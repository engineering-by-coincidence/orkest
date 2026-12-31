//! What a story makes of events, without a worker.

mod activity;
mod overview;
mod speech;

use std::hash::{DefaultHasher, Hash, Hasher};

use super::{Event, Job, Live, Mark, Overview, Standing, Step, Story, What};

/// When every run here begins.
const STARTED: u64 = 1_000;

/// A step of a command, which has no other with the same name.
fn job(pid: u32, command: &str, step: Step) -> What {
    let mut check = DefaultHasher::new();
    command.hash(&mut check);
    job_of(check.finish(), pid, command, step)
}

fn job_of(check: u64, pid: u32, command: &str, step: Step) -> What {
    What::Job(Job {
        pid,
        command: command.to_owned(),
        check,
        step,
    })
}

fn said(text: &str) -> What {
    What::Said(text.to_owned())
}

fn did(call: &str) -> What {
    What::Did(call.to_owned())
}

fn failed(reason: &str) -> What {
    What::Failed(reason.to_owned())
}

fn waits(pid: u32, reason: &str) -> Live {
    let waits_for = Some(reason.to_owned());
    Live { pid, waits_for }
}

fn runs(pid: u32) -> Live {
    let waits_for = None;
    Live { pid, waits_for }
}

/// A story of these, one second after the other.
fn story(events: impl IntoIterator<Item = What>) -> Story {
    let mut story = Story::default();
    for (at, what) in (STARTED + 1..).zip(events) {
        story.add(Event { at, what });
    }
    story
}

/// What there is to see while the run goes on and nothing of it is in the gate.
fn overview(story: &Story) -> Overview {
    story.overview(&Standing::GoesOn, STARTED, &[])
}

/// The points with a sign for each mark.
fn points(overview: &Overview) -> Vec<String> {
    let line = |mark, text: &str| match mark {
        Mark::Reported => format!("says {text}"),
        Mark::Passed => format!("passed {text}"),
        Mark::Failed => format!("failed {text}"),
    };
    let points = overview.points.iter();
    points.map(|it| line(it.mark, &it.text)).collect()
}

fn text(note: Option<&super::Note>) -> Option<&str> {
    note.map(|note| note.text.as_str())
}

//! Keeps the labels of the Herdr terminal that shows a worker as the pages in it have it.

use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use ork_herdr::{Context, WorkerStanding};

use crate::environment::Environment;
use crate::view::Badge;

/// How long Herdr is left alone after each question.
const PAUSE: Duration = Duration::from_secs(2);

/// The same when it gave no answer.
const LONG_PAUSE: Duration = Duration::from_secs(10);

/// The end for the thread that draws. It never waits.
pub(super) struct Badges {
    sender: Sender<Badge>,
    last: Option<Badge>,
}

/// The end for a thread that can wait for Herdr.
pub(super) struct Labels {
    context: Context,
    run: u32,
    badges: Receiver<Badge>,
    /// What the terminal may not have yet.
    wanted: Option<Badge>,
    not_before: Option<Instant>,
}

/// Both ends, or nothing outside Herdr.
pub(super) fn link(run: u32, environment: &Environment) -> Option<(Badges, Labels)> {
    let context = environment.herdr.clone()?;
    let (sender, badges) = mpsc::channel();
    let labels = Labels {
        context,
        run,
        badges,
        wanted: None,
        not_before: None,
    };
    Some((Badges { sender, last: None }, labels))
}

impl Badges {
    /// Passes a badge on if it is another one than the last.
    pub(super) fn tell(&mut self, badge: Badge) {
        if self.last.as_ref() != Some(&badge) {
            // Nobody listens once the terminal has turned out to be about something else.
            let _ = self.sender.send(badge.clone());
            self.last = Some(badge);
        }
    }
}

impl Labels {
    /// Puts what is new on the terminal, or leaves that to a later call when Herdr was asked just
    /// before. False when the terminal is not the one of this run.
    pub(super) fn renew(&mut self) -> bool {
        self.wanted = self.badges.try_iter().last().or(self.wanted.take());
        let is_early = self.not_before.is_some_and(|it| Instant::now() < it);
        let Some(badge) = self.wanted.as_ref().filter(|_| !is_early) else {
            return true;
        };
        let standing = WorkerStanding {
            run: self.run,
            state: badge.state,
            update: &badge.update,
        };
        let answer = ork_herdr::renew_worker(&self.context, &standing);
        let pause = if answer.is_ok() { PAUSE } else { LONG_PAUSE };
        self.not_before = Some(Instant::now() + pause);
        if answer.is_ok() {
            self.wanted = None;
        }
        answer.unwrap_or(true)
    }
}

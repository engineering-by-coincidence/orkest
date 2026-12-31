//! What the gate saw of a command that a worker started, for those who look on at its run.

use std::hash::{DefaultHasher, Hash, Hasher};

use ork_delegation::{Job, Runs, Step};
use ork_home::Home;

use crate::environment::{self, Environment};

pub(super) struct Witness {
    /// Nothing for a command that no worker started.
    run: Option<(Runs, u32)>,
    command: String,
    check: u64,
}

impl Witness {
    pub(super) fn new(home: &Home, words: &[String], environment: &Environment) -> Self {
        let mut check = DefaultHasher::new();
        (words, &environment.directory).hash(&mut check);
        Self {
            run: environment.run.map(|run| (Runs::new(home.root()), run)),
            command: ork_gate::summary(words),
            check: check.finish(),
        }
    }

    pub(super) fn saw(&self, step: Step) {
        let Some((runs, run)) = &self.run else {
            return;
        };
        let job = Job {
            pid: std::process::id(),
            command: self.command.clone(),
            check: self.check,
            step,
        };
        // A sandbox can forbid this. The command matters more than those who look on.
        let _ = runs.note_job(*run, environment::now().as_secs(), job);
    }
}

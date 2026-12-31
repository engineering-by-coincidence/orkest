//! What the gate saw of a command that a worker started, for those who look on at its run.

use ork_delegation::{Job, Runs, Step};
use ork_home::Home;

use crate::environment::{self, Environment};

/// The most letters of a command that is written down.
const LONGEST: usize = 200;

pub(super) struct Witness {
    /// Nothing for a command that no worker started.
    run: Option<(Runs, u32)>,
    command: String,
}

impl Witness {
    pub(super) fn new(home: &Home, words: &[String], environment: &Environment) -> Self {
        Self {
            run: environment.run.map(|run| (Runs::new(home.root()), run)),
            command: shown(words),
        }
    }

    pub(super) fn saw(&self, step: Step) {
        let Some((runs, run)) = &self.run else {
            return;
        };
        let job = Job {
            pid: std::process::id(),
            command: self.command.clone(),
            step,
        };
        // A sandbox can forbid this. The command matters more than those who look on.
        let _ = runs.note_job(*run, environment::now().as_secs(), job);
    }
}

/// The command with its arguments, on one line. Without them a filtered test that passes would settle
/// the failure of another one. The log of the run has them as well, and stays in the same place.
fn shown(words: &[String]) -> String {
    let line = words.join(" ");
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}...", line.split_at(end).0),
        None => line,
    }
}

//! Someone looks into a run, page by page.

use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use ork_delegation::{Live, Record, Runs, Standing};
use ork_gate::{Gate, Holder, Inside};

use super::labels::{self, Labels};
use crate::environment::{self, Environment, Pages};
use crate::error::Error;
use crate::output::Terminal;
use crate::texts;
use crate::view::{Key, Keys, View};

/// How often to look at the run and at the size of the terminal, unless a key is pressed.
const TICK: Duration = Duration::from_millis(100);

/// How often to ask the gate.
const GATE_TICK: Duration = Duration::from_secs(1);

/// Why nobody looks any more.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum End {
    /// The run has ended. Someone who opened it after that has closed the pages.
    Over,
    /// The pages are closed, and the run goes on.
    Closed,
    /// Ctrl-C.
    Interrupted,
}

/// Shows the pages about a run until it ends or someone closes them.
pub(super) fn watch(
    runs: &Runs,
    record: &Record,
    gate: Gate,
    environment: &Environment,
) -> Result<End, Error> {
    // It can have ended since its record was read, and then this has how.
    let record = match runs.standing(record) {
        Standing::Stopped => &runs.find(record.id).unwrap_or_else(|_| record.clone()),
        _ => record,
    };
    let standing = runs.standing(record);
    let goes_on = standing == Standing::GoesOn;
    let mut watch = runs.watch(record.id).map_err(Error::Look)?;
    let topic = runs.prompt(record.id).map(|prompt| texts::topic(&prompt));
    let topic = topic.unwrap_or_else(|| format!("run {}", record.id));
    let view = View::new(topic, record.started, standing, record.seconds);
    let mut view = view.within(&record.order.directory);
    let link = goes_on.then(|| labels::link(record.id, environment));
    let (mut badges, labels) = link.flatten().unzip();
    let live = goes_on.then(|| ask(gate, labels));
    let mut keys = Keys::default();
    let mut terminal = Terminal::take(environment.pages == Pages::Coloured)?;
    let closed = if goes_on { End::Closed } else { End::Over };
    loop {
        let seen = watch.look().map_err(Error::Look)?;
        if goes_on && !seen.goes_on {
            return Ok(End::Over);
        }
        view.hear(seen, live.as_ref().and_then(|it| it.try_iter().last()));
        let now = environment::now().as_secs();
        if let Some(badges) = &mut badges {
            badges.tell(view.badge(now));
        }
        let size = Terminal::size();
        terminal.draw(&view.screen(size, now), size)?;
        let Some(pressed) = Terminal::read(TICK)? else {
            return Ok(closed);
        };
        for key in keys.read(&pressed) {
            match key {
                Key::Close => return Ok(closed),
                Key::Interrupt => return Ok(End::Interrupted),
                _ => view.press(key),
            }
        }
    }
}

/// Asks the gate again and again, beside the drawing: it reads several files for each answer. Herdr
/// gets its labels from here as well, because it can be slow to answer.
fn ask(gate: Gate, mut labels: Option<Labels>) -> Receiver<Vec<Live>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        loop {
            // While the gate cannot be read, what it said last stays.
            if let Ok(inside) = gate.inside()
                && sender.send(live(inside)).is_err()
            {
                return;
            }
            if labels.as_mut().is_some_and(|it| !it.renew()) {
                labels = None;
            }
            thread::sleep(GATE_TICK);
        }
    });
    receiver
}

/// The jobs that the gate knows at the moment, by the process of each.
fn live(inside: Inside) -> Vec<Live> {
    let first = inside.holder.clone();
    let holders = inside.holder.into_iter().chain(inside.companion);
    let running = holders.chain(inside.peers).map(|it| Live {
        pid: it.pid,
        waits_for: None,
    });
    let waiting = inside.queue.into_iter().map(|it| Live {
        pid: it.holder.pid,
        waits_for: Some(reason(&it.reason, first.as_ref())),
    });
    running.chain(waiting).collect()
}

/// Why a job waits, for someone who does not know the words of the gate.
fn reason(reason: &str, first: Option<&Holder>) -> String {
    let reason = plain(reason);
    let Some(Holder {
        command, directory, ..
    }) = first
    else {
        return reason.to_owned();
    };
    let project = directory.file_name();
    let project = project.map(|name| format!(" in {}", name.to_string_lossy()));
    let project = project.unwrap_or_default();
    format!("{command}{project} runs first ({reason})")
}

fn plain(reason: &str) -> &str {
    match reason {
        "earlier waiter" => "another job is ahead in line",
        "exclusive holder" => "it runs alone",
        "exclusive command" => "this one has to run alone",
        "check slot busy" | "another harness active" => "there is no free place beside it",
        "finishing check" => "a check of the last turn still runs",
        "CPU busy" => "the processors are busy",
        "low memory" | "memory pressure" => "memory is short",
        "same checkout" => "both work in one checkout",
        "shared directory" => "both use one directory",
        "unknown checkout" | "unknown resources" => "both may use the same files",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use ork_delegation::Live;
    use ork_gate::{Holder, Inside};
    use serde_json::{from_value, json};

    use super::live;

    fn holder(pid: u32, command: &str) -> Holder {
        Holder {
            harness: None,
            exclusion: None,
            pid,
            command: command.to_owned(),
            directory: "/work/website".into(),
        }
    }

    #[test]
    fn the_gate_says_which_jobs_run_and_why_the_others_wait() {
        let waiting = json!({
            "holder": holder(3, "vitest run"), "since": 1, "order": 1, "policy": null,
            "reason": "CPU busy"
        });
        let inside = Inside {
            is_taken: true,
            holder: Some(holder(1, "cargo test")),
            companion: Some(holder(2, "tsc")),
            peers: vec![holder(4, "eslint")],
            queue: vec![from_value(waiting).unwrap()],
            ..Inside::default()
        };
        let runs = |pid| Live {
            pid,
            waits_for: None,
        };
        let waits = |reason: &str| Live {
            pid: 3,
            waits_for: Some(reason.to_owned()),
        };
        assert_eq!(
            live(inside),
            [
                runs(1),
                runs(2),
                runs(4),
                waits("cargo test in website runs first (the processors are busy)")
            ]
        );
    }

    #[test]
    fn a_job_that_waits_for_nobody_in_sight_has_only_the_reason() {
        let waiting = json!({
            "holder": holder(3, "vitest run"), "since": 1, "order": 1, "policy": null,
            "reason": "earlier waiter"
        });
        let inside = Inside {
            queue: vec![from_value(waiting).unwrap()],
            ..Inside::default()
        };
        assert_eq!(
            live(inside),
            [Live {
                pid: 3,
                waits_for: Some("another job is ahead in line".into())
            }]
        );
    }
}

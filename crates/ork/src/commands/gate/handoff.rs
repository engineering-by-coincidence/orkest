//! Operator view of the last pause and the live work that still needs attention.

use std::fmt;
use std::process::ExitCode;

use ork_delegation::Runs;
use ork_gate::{Checkpoint, Gate, Handoff};
use ork_sessions::{Session, Sessions, State};
use serde::Serialize;

use crate::cli::GateOptions;
use crate::commands::{home, own};
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::output;

#[derive(Serialize)]
struct Report {
    #[serde(flatten)]
    handoff: Handoff,
    pending: Vec<String>,
    working: Vec<String>,
    running: usize,
    gate_busy: bool,
    ready: bool,
}

pub(super) fn run(
    gate: &Gate,
    options: &GateOptions,
    format: output::Format,
    environment: &Environment,
) -> Result<ExitCode, Error> {
    let home = home(environment)?;
    let sessions = Sessions::new(home.root());
    let now = environment::now();
    let error = |e: std::io::Error| Error::Quiet(e.to_string());
    if let Some(text) = &options.checkpoint {
        let session = own(&sessions, environment)?;
        gate.checkpoint(point(&session), text).map_err(error)?;
        output::emit(&"Resume point saved. End this turn now.", format)?;
        return Ok(ExitCode::SUCCESS);
    }
    if (options.pause || options.resume)
        && (environment.is_worker || !environment.session_variables().is_empty())
    {
        return Err(Error::Quiet(
            "use Herdr or a terminal outside the agent to pause or resume".to_owned(),
        ));
    }
    let open = sessions.open(now.as_secs()).map_err(Error::Look)?;
    let working: Vec<_> = open
        .iter()
        .filter(|s| active(s))
        .map(|s| s.name.clone())
        .collect();
    let mut handoff = if options.pause {
        gate.pause(
            u64::try_from(now.as_millis()).unwrap_or(u64::MAX),
            open.iter().map(point).collect(),
        )
    } else if options.resume {
        gate.resume()
    } else {
        gate.handoff()
    }
    .map_err(error)?;
    handoff.include(open.iter().map(point));
    let pending = handoff.pending();
    let inside = gate.inside().map_err(Error::Look)?;
    let running = Runs::new(home.root()).going_on().len();
    let gate_busy = inside.is_taken
        || !inside.queue.is_empty()
        || matches!(inside.quiet, Some(ork_gate::Quiet::Urgent));
    let ready =
        handoff.paused && pending.is_empty() && working.is_empty() && running == 0 && !gate_busy;
    output::emit(
        &Report {
            handoff,
            pending,
            working,
            running,
            gate_busy,
            ready,
        },
        format,
    )?;
    Ok(ExitCode::SUCCESS)
}

fn active(session: &Session) -> bool {
    session.state == State::Working || !session.agents.is_empty()
}

pub(super) fn point(session: &Session) -> Checkpoint {
    Checkpoint {
        id: session.id.clone(),
        harness: session.harness.clone(),
        name: session.name.clone(),
        worktree: session.worktree.clone(),
        branch: ork_sessions::branch(&session.worktree),
        focus: session.focus.clone(),
        active: active(session),
        next: None,
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ready {
            writeln!(f, "Paused. All tracked work is quiet.")?;
        } else if self.handoff.paused {
            writeln!(
                f,
                "Paused. Waiting for {} checkpoints, {} working sessions, {} delegations. Gate busy: {}.",
                self.pending.len(),
                self.working.len(),
                self.running,
                self.gate_busy
            )?;
        } else if self.handoff.since_ms.is_none() {
            return write!(f, "No reboot pause recorded.");
        } else {
            writeln!(f, "Resumed. Last handoff:")?;
        }
        for s in &self.handoff.sessions {
            let next = s.next.as_deref().unwrap_or(if s.active {
                "checkpoint missing"
            } else {
                "idle at pause"
            });
            let branch = s.branch.as_deref().unwrap_or("-");
            let focus = s.focus.as_deref().unwrap_or("-");
            writeln!(
                f,
                "{} ({}, {}) {} [{branch}] — {focus} — {next}",
                s.name,
                s.harness,
                s.id,
                s.worktree.display()
            )?;
        }
        if self.handoff.paused {
            write!(
                f,
                "Check with ork gate --handoff. Release with ork gate --resume."
            )?;
        }
        Ok(())
    }
}

//! ork status: which sessions are open, what others do for them, and who is inside the gate.

use std::fmt;

use ork_delegation::{Kind, Record, Runs};
use ork_gate::{Gate, Inside, Quiet};
use ork_harness::{Effort, Harness};
use ork_home::Home;
use ork_sessions::{Session, Sessions};
use serde::Serialize;

use crate::age::age;
use crate::commands::{home, mail, running};
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::table::Table;

#[derive(Serialize)]
struct ListedSession {
    #[serde(flatten)]
    session: Session,
    branch: Option<String>,
    /// The effort that its user has chosen since its last event, which its terminal does not show yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    chosen_effort: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct Status {
    sessions: Vec<ListedSession>,
    /// The name of the session that asks.
    you: Option<String>,
    /// What is handed to the CLI of another harness, and goes on. One whose agent works in a pane is
    /// among the sessions instead.
    runs: Vec<Record>,
    gate: Inside,
    /// When this was so, in seconds since 1970.
    now: u64,
}

pub(crate) fn run(environment: &Environment) -> Result<Status, Error> {
    let home = home(environment)?;
    let own = running(&Sessions::new(home.root()), environment);
    look(&home, own, environment)
}

/// What a session sees, if it is one that asks.
pub(crate) fn look(
    home: &Home,
    own: Option<Session>,
    environment: &Environment,
) -> Result<Status, Error> {
    let now = environment::now().as_secs();
    let sessions: Vec<_> = Sessions::new(home.root())
        .open(now)
        .map_err(Error::Look)?
        .into_iter()
        .map(|session| ListedSession {
            branch: ork_sessions::branch(&session.worktree),
            chosen_effort: chosen_effort(&session, environment),
            session,
        })
        .collect();
    let mut runs = Runs::new(home.root()).going_on();
    runs.retain(|it| {
        let id = it.order.session.as_ref();
        let is_open = sessions.iter().any(|listed| Some(&listed.session.id) == id);
        !(it.order.pane && is_open)
    });
    mail::reconcile(home, None, None, environment);
    Ok(Status {
        sessions,
        you: own.map(|session| session.name),
        runs,
        gate: Gate::new(home.root()).inside().map_err(Error::Look)?,
        now,
    })
}

fn chosen_effort(session: &Session, environment: &Environment) -> Option<String> {
    let harness = Harness::from_name(&session.harness)?;
    let usual = || environment.places().home(harness);
    let home = session.home.clone().or_else(usual);
    match harness.chosen_effort(&session.id, session.transcript.as_deref(), home.as_deref())? {
        Effort::Named(level) => Some(level).filter(|it| session.effort.as_ref() != Some(it)),
        Effort::Default | Effort::Unchanged => None,
    }
}

impl fmt::Display for Status {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.sessions.is_empty() {
            writeln!(formatter, "no open sessions")?;
        }
        let sessions = self.sessions.iter().map(|it| self.session(it));
        let rows: Vec<_> = sessions
            .chain(self.runs.iter().map(|it| self.run(it)))
            .collect();
        if !rows.is_empty() {
            writeln!(formatter, "{}", Table(rows))?;
        }
        for entry in &self.gate.queue {
            let age = self.now.saturating_sub(entry.since);
            write!(formatter, "gate queue: {age}s, {}", entry.reason)?;
            if let Some(sample) = entry.pressure_at_start {
                write!(
                    formatter,
                    " ({}% busy on {} CPUs, {} MiB available at first sample)",
                    sample.busy_percent, sample.processors, sample.available_mib
                )?;
            }
            writeln!(formatter, " — {}", entry.holder)?;
        }
        for peer in &self.gate.peers {
            writeln!(formatter, "gate peer: {peer}")?;
        }
        if let Some(holder) = &self.gate.companion {
            writeln!(formatter, "gate check: {holder}")?;
        }
        if self.gate.sampling
            && let Some(holder) = &self.gate.holder
        {
            return write!(formatter, "gate: checking host load for {holder}");
        }
        if let Some(quiet) = &self.gate.quiet {
            write!(formatter, "gate: {}", quiet.reason())?;
            if let Quiet::Paused { pending, .. } = quiet {
                write!(
                    formatter,
                    " ({} pending, see ork gate --handoff)",
                    pending.len()
                )?;
            }
            if let Some(holder) = &self.gate.holder {
                write!(formatter, ", still running {holder}")?;
            }
            return Ok(());
        }
        match (self.gate.is_taken, &self.gate.holder) {
            (false, _) => write!(formatter, "gate: free"),
            (true, None) => write!(formatter, "gate: taken"),
            (true, Some(holder)) => write!(formatter, "gate: {holder}"),
        }
    }
}

impl Status {
    fn session(&self, listed: &ListedSession) -> [String; 6] {
        let session = &listed.session;
        let effort = listed.chosen_effort.as_ref().or(session.effort.as_ref());
        let is_you = self.you.as_ref() == Some(&session.name);
        let (activity, since) = session.activity();
        let age = age(self.now.saturating_sub(since));
        let agents = match session.agents.len() {
            0 => String::new(),
            1 => " (1 sub-agent)".to_owned(),
            count => format!(" ({count} sub-agents)"),
        };
        let account = session.home.as_deref().and_then(|home| home.file_name());
        let account = account.map(|name| format!(" ({})", name.to_string_lossy()));
        [
            session.name.clone() + if is_you { " (you)" } else { "" },
            format!("{activity} {age}{agents}"),
            session.harness.clone() + &account.unwrap_or_default(),
            model(session.model.as_deref(), effort.map(String::as_str)),
            session.worktree.display().to_string(),
            session.focus.clone().unwrap_or_default(),
        ]
    }

    fn run(&self, record: &Record) -> [String; 6] {
        let order = &record.order;
        let what = match order.kind {
            Kind::Consult => "a question",
            Kind::Run => "a task",
        };
        let caller = order.caller.as_ref();
        let caller = caller.map_or_else(String::new, |caller| format!(" from {caller}"));
        [
            format!("run {}", record.id),
            format!("working {}", age(self.now.saturating_sub(record.started))),
            order.harness.clone(),
            model(Some(&order.model), order.effort.as_deref()),
            order.directory.display().to_string(),
            format!("{what}{caller}"),
        ]
    }
}

fn model(model: Option<&str>, effort: Option<&str>) -> String {
    let model = model.filter(|it| !it.is_empty()).unwrap_or("-");
    let effort = effort.map(|effort| format!(" ({effort})"));
    model.to_owned() + &effort.unwrap_or_default()
}

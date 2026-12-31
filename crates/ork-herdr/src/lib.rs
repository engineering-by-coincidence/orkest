//! Labels and child terminals in Herdr.
//!
//! This crate knows the JSON-RPC socket of Herdr's core and the labels that ork puts on its
//! terminals, and nothing of harnesses, sessions or quota.

mod pane;
mod rpc;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;
use std::{fs, io};

pub use crate::pane::{Pane, PaneError, Seat, Shown, look, open_pane, seat, terminal_of};
use crate::rpc::{Child, Core, Exchange, Terminal};

/// Set by Herdr for every process that starts in one of its terminals.
pub const TERMINAL_VARIABLE: &str = "HC_TERMINAL_ID";
pub const SOCKET_VARIABLE: &str = "HC_TERMINAL_SOCKET";

const SESSION_LABEL: &str = "ork.session";
const RUN_LABEL: &str = "ork.run";
const QUOTA_LABEL: &str = "ork.quota";
const SESSION_KEYS: [&str; 9] = [
    SESSION_LABEL, "ork.name", "ork.harness", "ork.model", "ork.effort", "ork.state", "ork.agents",
    "ork.focus", QUOTA_LABEL,
];

/// Where the calling process sits in Herdr.
#[derive(Clone, Debug)]
pub struct Context {
    pub terminal: String,
    pub socket: PathBuf,
    /// The POSIX session id (`getsid`) of the process that called ork.
    pub process_session: Option<u32>,
}

/// What a terminal of an agent session carries as labels.
pub struct SessionLabels<'a> {
    pub id: &'a str,
    /// The earlier session id that this session took over on `/clear`, when it did.
    pub replaced: Option<&'a str>,
    pub name: &'a str,
    pub harness: &'a str,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub state: &'a str,
    pub agents: usize,
    pub focus: Option<&'a str>,
    pub quota: Option<&'a str>,
    pub directory: &'a Path,
}

/// What a terminal of a delegated worker carries as labels.
pub struct WorkerTerminal<'a> {
    pub run: u32,
    pub harness: &'a str,
    pub model: &'a str,
    pub effort: Option<&'a str>,
    pub focus: &'a str,
    pub directory: &'a Path,
    pub argv: &'a [String],
    pub env: BTreeMap<String, String>,
}

/// How the worker of a run stands, for the terminal that shows it.
pub struct WorkerStanding<'a> {
    pub run: u32,
    pub state: &'a str,
    /// Nothing when there is nothing to say.
    pub update: &'a str,
}

/// Updates the labels of a session's terminal, and removes any `gone_ids` in the same connection.
/// Returns true when a terminal carries this session, and an error when its labels may be old.
pub fn sync(
    context: &Context,
    session: &SessionLabels<'_>,
    gone_ids: &[&str],
    deadline: Option<Instant>,
    is_open: impl Fn(&str) -> bool,
    is_working: impl Fn(&str) -> bool,
) -> io::Result<bool> {
    let mut core = Core::connect(&context.socket, deadline);
    let synced = sync_on(&mut core, context, session, &is_open, &is_working);
    clear_many_on(&mut core, context, gone_ids);
    synced
}

/// Puts the quota of each session in `quotas` on the terminal that carries it, and leaves the other
/// labels alone. An empty one is taken off.
pub fn renew_quotas(context: &Context, quotas: &BTreeMap<&str, String>, deadline: Option<Instant>) {
    let mut core = Core::connect(&context.socket, deadline);
    for terminal in core.list().unwrap_or_default() {
        let Some(quota) = label_of(&terminal).and_then(|id| quotas.get(id)) else {
            continue;
        };
        let shown = terminal.labels.get(QUOTA_LABEL);
        if is_live(&terminal) && shown.map_or("", String::as_str) != quota {
            let patch = BTreeMap::from([(QUOTA_LABEL.to_owned(), quota.clone())]);
            let _ = core.label(&terminal.address, &patch);
        }
    }
}

/// Removes all session labels of `session_id` from any terminal that still carries it.
pub fn clear(context: &Context, session_id: &str) {
    clear_many(context, &[session_id], None);
}

/// Removes all session labels of each id in `session_ids` from any terminal that still carries it,
/// within one shared connection budget.
pub fn clear_many(context: &Context, session_ids: &[&str], deadline: Option<Instant>) {
    if session_ids.is_empty() {
        return;
    }
    let mut core = Core::connect(&context.socket, deadline);
    clear_many_on(&mut core, context, session_ids);
}

/// Opens a child terminal below the caller's terminal, ignoring any failure.
pub fn spawn_worker(
    context: &Context,
    caller_session_id: Option<&str>,
    worker: &WorkerTerminal<'_>,
) {
    let mut core = Core::connect(&context.socket, None);
    spawn_on(&mut core, context, caller_session_id, worker);
}

/// Brings the labels of the caller's own terminal up to date. False when that is not the terminal of
/// this run, and an error when Herdr gives no answer.
pub fn renew_worker(context: &Context, worker: &WorkerStanding<'_>) -> io::Result<bool> {
    let mut core = Core::connect(&context.socket, None);
    let terminal = core.get(&context.terminal)?;
    if terminal.labels.get(RUN_LABEL) != Some(&worker.run.to_string()) {
        return Ok(false);
    }
    let mut patch = BTreeMap::new();
    for (key, value) in [("ork.state", worker.state), ("ork.update", worker.update)] {
        if terminal.labels.get(key).map_or("", String::as_str) != value {
            patch.insert(key.to_owned(), value.to_owned());
        }
    }
    core.label(&terminal.address, &patch)?;
    Ok(true)
}

fn sync_on<Transport: Exchange>(
    core: &mut Core<Transport>,
    context: &Context,
    session: &SessionLabels<'_>,
    is_open: &impl Fn(&str) -> bool,
    is_working: &impl Fn(&str) -> bool,
) -> io::Result<bool> {
    let from_env = core.get(&context.terminal).ok().filter(is_live);
    let belongs = from_env
        .as_ref()
        .is_some_and(|terminal| belongs_to(terminal, context.process_session));
    let (chosen, listed) = if let Some(terminal) = from_env.filter(|_| belongs) {
        if busy_with_other(&terminal, session.id, is_working) {
            return Ok(false);
        }
        let need_list = label_of(&terminal) != Some(session.id) || session.replaced.is_some();
        let listed = need_list.then(|| core.list().ok());
        (terminal, listed.flatten())
    } else {
        let terminals = core.list()?;
        let Some(chosen) = choose(&terminals, session, is_open) else {
            return Ok(false);
        };
        if busy_with_other(&chosen, session.id, is_working) {
            return Ok(false);
        }
        (chosen, Some(terminals))
    };

    if let Some(terminals) = &listed {
        for former in terminals
            .iter()
            .filter(|it| is_live(it) && it.address != chosen.address)
            .filter(|it| carries_session_or_replaced(it, session))
        {
            let _ = apply_diff(core, former, &BTreeMap::new());
        }
    }
    let desired = desired_session_labels(session);
    apply_diff(core, &chosen, &desired)?;
    Ok(true)
}

#[cfg(test)]
fn clear_on<Transport: Exchange>(core: &mut Core<Transport>, context: &Context, session_id: &str) {
    clear_many_on(core, context, &[session_id]);
}

fn clear_many_on<Transport: Exchange>(
    core: &mut Core<Transport>,
    context: &Context,
    session_ids: &[&str],
) {
    if session_ids.is_empty() {
        return;
    }
    let empty = BTreeMap::new();
    let mut skipped = None;
    if let Ok(terminal) = core.get(&context.terminal)
        && carries_any(&terminal, session_ids)
    {
        let _ = apply_diff(core, &terminal, &empty);
        if carries_all(&terminal, session_ids) {
            return;
        }
        skipped = Some(terminal.address);
    }
    let Ok(terminals) = core.list() else {
        return;
    };
    for terminal in terminals
        .iter()
        .filter(|it| Some(it.address.as_str()) != skipped.as_deref())
        .filter(|it| carries_any(it, session_ids))
    {
        let _ = apply_diff(core, terminal, &empty);
    }
}

fn carries_session_or_replaced(terminal: &Terminal, session: &SessionLabels<'_>) -> bool {
    let label = label_of(terminal);
    label == Some(session.id) || (session.replaced.is_some() && label == session.replaced)
}

fn carries_any(terminal: &Terminal, session_ids: &[&str]) -> bool {
    is_live(terminal) && label_of(terminal).is_some_and(|id| session_ids.contains(&id))
}

fn carries_all(terminal: &Terminal, session_ids: &[&str]) -> bool {
    label_of(terminal).is_some_and(|id| session_ids.iter().all(|wanted| *wanted == id))
}

fn spawn_on<Transport: Exchange>(
    core: &mut Core<Transport>,
    context: &Context,
    caller_session_id: Option<&str>,
    worker: &WorkerTerminal<'_>,
) {
    let parent = parent_terminal(core, context, caller_session_id);
    let child = Child {
        argv: worker.argv,
        cwd: worker.directory,
        env: worker.env.clone(),
        labels: worker_labels(worker),
        outlive_parent: false,
    };
    let _ = core.run(&parent, &child);
}

fn parent_terminal<Transport: Exchange>(
    core: &mut Core<Transport>,
    context: &Context,
    caller_session_id: Option<&str>,
) -> String {
    let Some(id) = caller_session_id else {
        return context.terminal.clone();
    };
    if let Ok(terminal) = core.get(&context.terminal)
        && is_live(&terminal)
        && label_of(&terminal) == Some(id)
    {
        return terminal.address;
    }
    if let Ok(terminals) = core.list()
        && let Some(found) = terminals
            .into_iter()
            .find(|it| is_live(it) && label_of(it) == Some(id))
    {
        return found.address;
    }
    context.terminal.clone()
}

fn choose(
    terminals: &[Terminal],
    session: &SessionLabels<'_>,
    is_open: &impl Fn(&str) -> bool,
) -> Option<Terminal> {
    if let Some(existing) = terminals
        .iter()
        .find(|it| is_live(it) && label_of(it) == Some(session.id))
    {
        return Some(existing.clone());
    }
    if let Some(previous) = session.replaced
        && let Some(handed_over) = terminals
            .iter()
            .find(|it| is_live(it) && label_of(it) == Some(previous))
    {
        return Some(handed_over.clone());
    }
    if session.harness != "codex" {
        return None;
    }
    let mut candidates = terminals.iter().filter(|it| {
        is_live(it)
            && !it.address.contains('/')
            && it.status.as_ref().and_then(|s| s.app.as_deref()) == Some("codex")
            && same_directory(&it.cwd, session.directory)
            && label_of(it).is_none_or(|other| other == session.id || !is_open(other))
    });
    let only = candidates.next()?;
    candidates.next().is_none().then(|| only.clone())
}

fn is_live(terminal: &Terminal) -> bool {
    terminal.state != "finished"
}

fn belongs_to(terminal: &Terminal, process_session: Option<u32>) -> bool {
    process_session.is_some() && terminal.pid == process_session
}

fn label_of(terminal: &Terminal) -> Option<&str> {
    terminal
        .labels
        .get(SESSION_LABEL)
        .map(String::as_str)
        .filter(|value| !value.is_empty())
}

fn busy_with_other(terminal: &Terminal, own_id: &str, is_working: &impl Fn(&str) -> bool) -> bool {
    label_of(terminal).is_some_and(|other| other != own_id && is_working(other))
}

fn desired_session_labels<'a>(session: &'a SessionLabels<'a>) -> BTreeMap<&'static str, String> {
    let agents = (session.agents > 0).then(|| session.agents.to_string());
    let pairs = [
        ("ork.session", Some(session.id)),
        ("ork.name", Some(session.name)),
        ("ork.harness", Some(session.harness)),
        ("ork.model", session.model),
        ("ork.effort", session.effort),
        ("ork.state", Some(session.state)),
        ("ork.agents", agents.as_deref()),
        ("ork.focus", session.focus),
        (QUOTA_LABEL, session.quota),
    ];
    pairs
        .into_iter()
        .filter_map(|(key, value)| {
            let value = value.filter(|it| !it.is_empty())?;
            Some((key, value.to_owned()))
        })
        .collect()
}

fn worker_labels(worker: &WorkerTerminal<'_>) -> BTreeMap<String, String> {
    let run = worker.run.to_string();
    let pairs = [
        (RUN_LABEL, Some(run.as_str())),
        ("ork.harness", Some(worker.harness)),
        ("ork.model", Some(worker.model)),
        ("ork.effort", worker.effort),
        ("ork.state", Some("working")),
        ("ork.focus", Some(worker.focus)),
    ];
    pairs
        .into_iter()
        .filter_map(|(key, value)| {
            let value = value.filter(|it| !it.is_empty())?;
            Some((key.to_owned(), value.to_owned()))
        })
        .collect()
}

fn apply_diff<Transport: Exchange>(
    core: &mut Core<Transport>,
    terminal: &Terminal,
    desired: &BTreeMap<&'static str, String>,
) -> io::Result<()> {
    let diff = label_diff(&terminal.labels, desired);
    core.label(&terminal.address, &diff)
}

fn label_diff(
    current: &BTreeMap<String, String>,
    desired: &BTreeMap<&'static str, String>,
) -> BTreeMap<String, String> {
    let mut diff = BTreeMap::new();
    for key in SESSION_KEYS {
        let now = current
            .get(key)
            .map(String::as_str)
            .filter(|it| !it.is_empty());
        let want = desired
            .get(key)
            .map(String::as_str)
            .filter(|it| !it.is_empty());
        if now != want {
            diff.insert(key.to_owned(), want.unwrap_or_default().to_owned());
        }
    }
    diff
}

fn same_directory(left: &Path, right: &Path) -> bool {
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    real(left) == real(right)
}

#[cfg(test)]
mod tests;

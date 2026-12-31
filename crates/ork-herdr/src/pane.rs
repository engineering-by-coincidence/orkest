//! Agents that work in a pane of their own, beside the agent that asked for them.
//!
//! The window of Herdr shows every terminal that has the labels of a space and a tab as a pane of that
//! tab. It adds the pane at the right, does not move the focus, and makes a tab for an id that it does
//! not know. When the program ends, the terminal and its pane are gone.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};
use std::{fmt, io};

use crate::rpc::{Child, Core, Exchange, Terminal};
use crate::{Context, SESSION_LABEL, is_live, label_of, parent_terminal};

/// The run that an agent works for in its pane. It is not `ork.run`, which is for a worker without a
/// session of its own.
const TASK_LABEL: &str = "ork.task";
const SPACE_LABEL: &str = "herdr.space";
const TAB_LABEL: &str = "herdr.tab";

/// How many agents have their panes beside the caller. Each one halves the last pane, so a third one
/// would have about thirty columns.
const BESIDE: usize = 2;

/// How many of the others share a tab.
const TOGETHER: usize = 3;

/// How long the core may take. Without an answer there is no pane, so this waits longer than a hook.
const PATIENCE: Duration = Duration::from_secs(5);

/// Where someone sits who can have a pane beside them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Seat {
    terminal: String,
    space: String,
    tab: String,
}

/// An agent that is to work in a pane.
pub struct Pane<'a> {
    pub task: u32,
    pub harness: &'a str,
    pub model: &'a str,
    pub effort: Option<&'a str>,
    pub focus: &'a str,
    pub directory: &'a Path,
    pub argv: &'a [String],
    pub env: BTreeMap<String, String>,
}

/// What a terminal shows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Shown {
    /// The session with this id.
    Session(String),
    /// A program that no hook has said anything about, so far or any more.
    NoSession,
    /// Nothing, because its program has ended.
    Gone,
}

/// Why nobody can have a pane beside the caller.
#[derive(Debug)]
pub enum PaneError {
    /// The core does not answer. A sandbox can keep the caller from it.
    NoCore(io::Error),
    /// The caller is in no tab of a window.
    NoTab,
    /// The caller works in such a pane itself, for the run with this number.
    InPane(String),
}

impl fmt::Display for PaneError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoCore(error) => write!(formatter, "could not reach Herdr: {error}"),
            Self::NoTab => write!(formatter, "this terminal is in no tab of Herdr"),
            Self::InPane(task) => write!(
                formatter,
                "you work in a pane for run {task} already; tell the agent that handed you the task \
                 what you need from another one"
            ),
        }
    }
}

impl std::error::Error for PaneError {}

/// Finds the tab that the caller sits in, by the id of its session if there is one.
pub fn seat(context: &Context, caller_session_id: Option<&str>) -> Result<Seat, PaneError> {
    seat_on(&mut connect(context), context, caller_session_id)
}

/// Opens a pane for an agent, and returns the address of its terminal. Whoever opens two at a time has
/// to do that one after the other, because the first one decides where the second one goes.
pub fn open_pane(context: &Context, seat: &Seat, pane: &Pane<'_>) -> io::Result<String> {
    open_on(&mut connect(context), seat, pane)
}

/// What the terminal with this address shows now.
pub fn look(context: &Context, terminal: &str) -> io::Result<Shown> {
    look_on(&mut connect(context), terminal)
}

/// The address of the terminal that shows the session with this id, if one does.
pub fn terminal_of(context: &Context, session: &str) -> io::Result<Option<String>> {
    terminal_of_on(&mut connect(context), session)
}

fn connect(context: &Context) -> Core<crate::rpc::Socket> {
    Core::until(&context.socket, Instant::now() + PATIENCE)
}

pub(crate) fn seat_on<Transport: Exchange>(
    core: &mut Core<Transport>,
    context: &Context,
    caller_session_id: Option<&str>,
) -> Result<Seat, PaneError> {
    let terminals = core.list().map_err(PaneError::NoCore)?;
    let own = parent_terminal(core, context, caller_session_id);
    let named = |address: &str| {
        let mut live = terminals.iter().filter(|it| is_live(it));
        live.find(|it| it.address == address)
    };
    // A session that was resumed runs in a terminal of its own, below the one that is in the tab.
    let above = |it: &&Terminal| it.parent.as_deref().and_then(named);
    let line = std::iter::successors(named(&own), above).take(terminals.len());
    let mut place = None;
    for terminal in line {
        if let Some(task) = terminal.labels.get(TASK_LABEL) {
            return Err(PaneError::InPane(task.clone()));
        }
        place = place.or_else(|| place_of(terminal));
    }
    let (space, tab) = place.ok_or(PaneError::NoTab)?;
    Ok(Seat {
        terminal: own,
        space: space.to_owned(),
        tab: tab.to_owned(),
    })
}

fn place_of(terminal: &Terminal) -> Option<(&str, &str)> {
    let label = |key| terminal.labels.get(key).map(String::as_str);
    label(SPACE_LABEL).zip(label(TAB_LABEL))
}

pub(crate) fn open_on<Transport: Exchange>(
    core: &mut Core<Transport>,
    seat: &Seat,
    pane: &Pane<'_>,
) -> io::Result<String> {
    let terminals = core.list()?;
    let agents = terminals
        .iter()
        .filter(|it| is_live(it) && it.labels.contains_key(TASK_LABEL));
    let tabs: Vec<&str> = agents.filter_map(|it| Some(place_of(it)?.1)).collect();
    let tab = tab_for(&seat.tab, &tabs);
    let child = Child {
        argv: pane.argv,
        cwd: pane.directory,
        env: pane.env.clone(),
        labels: labels(pane, &seat.space, &tab),
        // Its user may be about to type something when the caller ends.
        outlive_parent: true,
    };
    Ok(core.run(&seat.terminal, &child)?.address)
}

pub(crate) fn look_on<Transport: Exchange>(
    core: &mut Core<Transport>,
    terminal: &str,
) -> io::Result<Shown> {
    // The core refuses to show one that is gone, but it can refuse for other reasons too.
    let mut terminals = core.list()?.into_iter();
    let found = terminals.find(|it| it.address == terminal && is_live(it));
    Ok(found.map_or(Shown::Gone, |mut it| {
        let session = it.labels.remove(SESSION_LABEL);
        session.map_or(Shown::NoSession, Shown::Session)
    }))
}

pub(crate) fn terminal_of_on<Transport: Exchange>(
    core: &mut Core<Transport>,
    session: &str,
) -> io::Result<Option<String>> {
    let mut terminals = core.list()?.into_iter();
    let found = terminals.find(|it| is_live(it) && label_of(it) == Some(session));
    Ok(found.map(|it| it.address))
}

/// The tab for one more agent, when these are the tabs of those that there are.
fn tab_for(own: &str, taken: &[&str]) -> String {
    let count = |tab: &str| taken.iter().filter(|it| **it == tab).count();
    if count(own) < BESIDE {
        return own.to_owned();
    }
    let further = (1..=taken.len()).map(|number| format!("{own}-agents-{number}"));
    let mut free = further.filter(|tab| count(tab) < TOGETHER);
    // There is one, because not all of them can be full.
    free.next().unwrap_or_else(|| own.to_owned())
}

fn labels(pane: &Pane<'_>, space: &str, tab: &str) -> BTreeMap<String, String> {
    let task = pane.task.to_string();
    let pairs = [
        (SPACE_LABEL, Some(space)),
        (TAB_LABEL, Some(tab)),
        (TASK_LABEL, Some(task.as_str())),
        ("ork.harness", Some(pane.harness)),
        ("ork.model", Some(pane.model)),
        ("ork.effort", pane.effort),
        ("ork.focus", Some(pane.focus)),
    ];
    let pairs = pairs.into_iter();
    let known = pairs.filter_map(|(key, value)| Some((key, value.filter(|it| !it.is_empty())?)));
    known
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::tab_for;

    #[test]
    fn two_agents_sit_beside_the_caller_and_three_in_each_further_tab() {
        let mut tabs: Vec<String> = Vec::new();
        for _ in 0..9 {
            let taken: Vec<_> = tabs.iter().map(String::as_str).collect();
            tabs.push(tab_for("w1", &taken));
        }
        let expected = [
            "w1", "w1", "w1-agents-1", "w1-agents-1", "w1-agents-1", "w1-agents-2", "w1-agents-2",
            "w1-agents-2", "w1-agents-3",
        ];
        assert_eq!(tabs, expected);
    }

    #[test]
    fn a_place_that_is_free_again_is_taken_first() {
        let further = ["w1", "w1-agents-1", "w1-agents-1", "w1-agents-2"];
        assert_eq!(tab_for("w1", &further), "w1");
        let beside = ["w1", "w1", "w1-agents-2", "w1-agents-2", "w1-agents-2"];
        assert_eq!(tab_for("w1", &beside), "w1-agents-1");
        // The agents in the tabs of others do not count.
        assert_eq!(tab_for("w1", &["w2", "w2", "w2-agents-1"]), "w1");
    }
}

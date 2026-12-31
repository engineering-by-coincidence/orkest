//! Panes for agents: whose tab they go to, how they are started, and what they show.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use serde_json::{Value, json};

use super::{FakeCore, context};
use crate::pane::{look_on, open_on, seat_on, terminal_of_on};
use crate::rpc::{Core, Exchange};
use crate::{Pane, PaneError, Seat, Shown};

/// Labels a terminal that there is.
fn label(fake: &mut FakeCore, address: &str, labels: &[(&str, &str)]) {
    let mut terminals = fake.terminals.iter_mut();
    let terminal = terminals.find(|it| it.address == address).unwrap();
    for (key, value) in labels {
        let _ = terminal
            .labels
            .insert((*key).to_owned(), (*value).to_owned());
    }
}

/// A shell in a tab, and a session in a terminal below that one, as after a resume.
fn resumed() -> FakeCore {
    let mut fake = FakeCore::default();
    fake.add("t1", 101, "/work", None);
    label(
        &mut fake,
        "t1",
        &[("herdr.space", "s1"), ("herdr.tab", "w1")],
    );
    fake.add("t2", 102, "/work", Some("claude"));
    fake.terminals[1].parent = Some("t1".into());
    label(&mut fake, "t2", &[("ork.session", "s-0")]);
    fake
}

fn sit(fake: &mut FakeCore, terminal: &str, session: Option<&str>) -> Result<Seat, PaneError> {
    let mut core = Core::with_transport(fake);
    seat_on(&mut core, &context(terminal, 999), session)
}

fn open(fake: &mut FakeCore, seat: &Seat, task: u32) -> String {
    let argv = ["/usr/bin/env", "/bin/codex", "Fix it."].map(str::to_owned);
    let pane = Pane {
        task,
        harness: "codex",
        model: "m-1",
        effort: None,
        focus: "Fix it.",
        directory: Path::new("/work"),
        argv: &argv,
        env: BTreeMap::from([("CODEX_HOME".into(), "/h/.codex-2".into())]),
    };
    open_on(&mut Core::with_transport(fake), seat, &pane).unwrap()
}

fn last_call(fake: &FakeCore) -> &Value {
    let mut calls = fake.calls.iter().rev();
    let (_, params) = calls.find(|(method, _)| method == "terminal.run").unwrap();
    params
}

#[test]
fn a_pane_goes_to_the_tab_of_the_caller_and_outlives_it() {
    let mut fake = resumed();
    // The variables name the first window of a shared server, but the session is in the other one.
    for (terminal, session) in [("t2", None), ("t1", Some("s-0"))] {
        let seat = sit(&mut fake, terminal, session).unwrap();
        assert_eq!(
            open(&mut fake, &seat, 7),
            format!("t{}", fake.terminals.len())
        );
        assert_eq!(
            last_call(&fake),
            &json!({
                "parent": "t2",
                "rm": true,
                "no_notify": true,
                "outlive_parent": true,
                "cwd": "/work",
                "env": { "CODEX_HOME": "/h/.codex-2" },
                "argv": ["/usr/bin/env", "/bin/codex", "Fix it."],
                "labels": {
                    "herdr.space": "s1",
                    "herdr.tab": "w1",
                    "ork.task": "7",
                    "ork.harness": "codex",
                    "ork.model": "m-1",
                    "ork.focus": "Fix it.",
                },
            })
        );
    }
}

#[test]
fn only_agents_that_still_work_in_a_pane_take_up_room() {
    let mut fake = resumed();
    let seat = sit(&mut fake, "t2", None).unwrap();
    let tab = |fake: &FakeCore| last_call(fake)["labels"]["herdr.tab"].clone();
    let first = open(&mut fake, &seat, 1);
    let _ = open(&mut fake, &seat, 2);
    assert_eq!(tab(&fake), "w1");
    let _ = open(&mut fake, &seat, 3);
    assert_eq!(tab(&fake), "w1-agents-1");
    fake.terminals.retain(|it| it.address != first);
    let _ = open(&mut fake, &seat, 4);
    assert_eq!(tab(&fake), "w1");
}

#[test]
fn nobody_opens_a_pane_from_a_pane_or_from_outside_of_a_tab() {
    let mut fake = resumed();
    let seat = sit(&mut fake, "t2", None).unwrap();
    let agent = open(&mut fake, &seat, 7);
    let is_in_pane = |fake: &mut FakeCore, terminal: &str| matches!(sit(fake, terminal, None), Err(PaneError::InPane(task)) if task == "7");
    assert!(is_in_pane(&mut fake, &agent));
    // What the agent starts in a terminal of its own is no way around that.
    fake.add("t9", 109, "/work", None);
    fake.terminals.last_mut().unwrap().parent = Some(agent);
    assert!(is_in_pane(&mut fake, "t9"));

    let mut elsewhere = FakeCore::default();
    elsewhere.add("t1", 101, "/work", None);
    for terminal in ["t1", "t5"] {
        let refusal = sit(&mut elsewhere, terminal, None);
        assert!(matches!(refusal, Err(PaneError::NoTab)));
    }
    // Two terminals that name each other as their parent are no reason to go round for ever.
    elsewhere.add("t2", 102, "/work", None);
    elsewhere.terminals[0].parent = Some("t2".into());
    elsewhere.terminals[1].parent = Some("t1".into());
    assert!(matches!(
        sit(&mut elsewhere, "t1", None),
        Err(PaneError::NoTab)
    ));
}

#[test]
fn a_pane_shows_its_session_until_it_is_gone() {
    let mut fake = resumed();
    let look = |fake: &mut FakeCore, terminal: &str| {
        look_on(&mut Core::with_transport(fake), terminal).unwrap()
    };
    assert_eq!(look(&mut fake, "t2"), Shown::Session("s-0".into()));
    assert_eq!(look(&mut fake, "t1"), Shown::NoSession);
    assert_eq!(look(&mut fake, "t7"), Shown::Gone);
    let find = |fake: &mut FakeCore, session: &str| {
        terminal_of_on(&mut Core::with_transport(fake), session).unwrap()
    };
    assert_eq!(find(&mut fake, "s-0").as_deref(), Some("t2"));
    assert_eq!(find(&mut fake, "s-1"), None);
    fake.terminals[1].state = "finished".into();
    assert_eq!(look(&mut fake, "t2"), Shown::Gone);
    assert_eq!(find(&mut fake, "s-0"), None);
}

/// A core that is about to start again.
struct NoCore;

impl Exchange for NoCore {
    fn ask(&mut self, _: &str, _: Value) -> io::Result<Value> {
        Err(io::ErrorKind::ConnectionRefused.into())
    }
}

#[test]
fn a_core_that_does_not_answer_does_not_mean_that_a_pane_is_gone() {
    assert!(look_on(&mut Core::with_transport(NoCore), "t2").is_err());
    let seat = seat_on(&mut Core::with_transport(NoCore), &context("t2", 999), None);
    assert!(matches!(seat, Err(PaneError::NoCore(_))));
}

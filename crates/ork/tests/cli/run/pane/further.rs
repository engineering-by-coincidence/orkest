//! More work for an agent that is in a pane already.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use super::{CALLER, Tab};
use crate::harness::{agent, event, name, prompt, sessions};
use crate::support::wait_until;

/// An agent that has answered once.
fn answered() -> Tab {
    let tab = Tab::new();
    let run = tab.hand(&[]);
    tab.says(2, "ONE");
    assert_eq!(run.finish().code, Some(0));
    tab
}

/// The session of the agent sends an event from another terminal, or from none.
fn sends_from(tab: &Tab, terminal: Option<&str>, event: &Value) -> String {
    let hook = tab.sandbox.prepare(&["hook", "codex"]);
    let hook = match terminal {
        Some(terminal) => tab.core.attach(hook, terminal),
        None => hook,
    };
    let run = hook.input(&event.to_string()).run();
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    run.stdout
}

fn has_begun(tab: &Tab, number: u32) {
    let record = tab
        .sandbox
        .ork_home()
        .join(format!("runs/{number}/record.json"));
    wait_until("the next run", || {
        fs::read_to_string(&record).is_ok_and(|it| it.contains("\"terminal\""))
    });
}

#[test]
fn an_agent_asks_nobody_only_where_its_user_allows_that() {
    let asks = "--approve-for-me";
    let does_not = "--dangerously-bypass-approvals-and-sandbox";
    for (permit, is_allowed) in [
        (json!({ "harness": "codex" }), false),
        (json!({ "harness": "codex", "yolo": false }), false),
        (
            json!({ "harness": "codex", "model": "m-2", "yolo": true }),
            false,
        ),
        (
            json!({ "harness": "codex", "model": "m-*", "yolo": true }),
            true,
        ),
    ] {
        let tab = Tab::new();
        let file = tab.sandbox.user_home().join(".config/ork/policy.json");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let policy = json!({ "/": [{ "harness": "codex" }, permit] });
        fs::write(&file, policy.to_string()).unwrap();
        let run = tab.hand(&[]);
        let words = tab.words();
        let has = |option: &str| words.lines().any(|it| it == option);
        assert_eq!(
            (has(asks), has(does_not)),
            (!is_allowed, is_allowed),
            "{policy}"
        );
        tab.says(2, "ONE");
        let run = run.finish();
        assert_eq!(run.code, Some(0));
        let note = "and asks nobody before it acts, as its user allows";
        assert_eq!(run.stderr.contains(note), is_allowed, "{}", run.stderr);
    }
}

#[test]
fn an_agent_is_shown_with_its_task_until_it_says_what_it_does() {
    let tab = Tab::new();
    let run = tab.hand(&[]);
    let focus = || {
        let session = sessions(&tab.sandbox).into_iter();
        let mut session = session.filter(|it| it["id"] == "s-1");
        session.next().expect("its session is open")["focus"].clone()
    };
    assert_eq!(focus(), "Fix it.");
    let terminals = tab.core.terminals();
    let mut labels = terminals.iter().map(|it| tab.core.labels(&it.address));
    let is_its = |labels: &std::collections::BTreeMap<String, String>| {
        labels.get("ork.session").is_some_and(|it| it == "s-1")
            && labels.get("ork.focus").is_some_and(|it| it == "Fix it.")
    };
    assert!(labels.any(|it| is_its(&it)));

    let own = agent(&tab.sandbox, "codex", "s-1", &["focus", "Correct the lock"]);
    assert_eq!(own.run().code, Some(0));
    tab.says(2, "ONE");
    assert_eq!(run.finish().code, Some(0));
    let again = tab.prepare(&["run", "--after", "1", "More."]).start();
    has_begun(&tab, 2);
    tab.sends(3, &prompt("codex", "s-1", "/"));
    tab.says(4, "TWO");
    assert_eq!(again.finish().code, Some(0));
    assert_eq!(focus(), "Correct the lock");
}

#[test]
fn a_session_that_was_opened_again_elsewhere_goes_on_there() {
    let tab = answered();
    tab.close();
    tab.core.add_own_terminal("t99", Path::new("/"));
    sends_from(&tab, Some("t99"), &prompt("codex", "s-1", "/"));
    let said = |text: &str| event("Stop", "s-1", json!({ "last_assistant_message": text }));
    sends_from(&tab, Some("t99"), &said("BACK"));

    let again = tab.prepare(&["run", "--after", "1", "More."]).start();
    has_begun(&tab, 2);
    let read = sends_from(&tab, Some("t99"), &prompt("codex", "s-1", "/"));
    // Its answer comes without mail.
    assert!(read.contains("More."), "{read}");
    assert!(read.contains("Do not send it as mail too."), "{read}");
    assert!(!read.contains("To answer,"), "{read}");
    sends_from(&tab, Some("t99"), &said("TWO"));
    let again = again.finish();
    assert_eq!((again.code, again.stdout.as_str()), (Some(0), "TWO\n"));
    let look = tab.ork(&["run", "follow", "2", "--json"]).stdout;
    let look: Value = serde_json::from_str(&look).unwrap();
    assert_eq!(look["terminal"], "t99");
}

#[test]
fn a_session_that_no_terminal_shows_gets_no_work() {
    let tab = answered();
    tab.close();
    sends_from(&tab, None, &prompt("codex", "s-1", "/"));
    let child = name(&tab.sandbox, "s-1");
    let again = tab.ork(&["run", "--after", "1", "More."]);
    let reason = format!(
        "error: no terminal of Herdr shows {child}, the session of run 1, so its answer would be lost\nto \
         write to it without waiting: ork mail send {child} '...'\n"
    );
    assert_eq!((again.code, again.stderr), (Some(1), reason));
    assert!(!tab.sandbox.ork_home().join("runs/2").exists());
    assert!(!tab.sandbox.ork_home().join("mail").exists());
}

#[test]
fn many_messages_do_not_keep_the_next_task_from_waking_the_agent() {
    let tab = Tab::new();
    let run = tab.hand(&[]);
    let child = name(&tab.sandbox, "s-1");
    for _ in 0..8 {
        let sent = tab.ork(&["mail", "send", &child, "Note."]);
        assert_eq!(sent.code, Some(0), "{}", sent.stderr);
    }
    assert!(tab.says(2, "ONE").contains("Note."));
    tab.says(3, "TWO");
    assert_eq!(run.finish().code, Some(0));
    let again = tab.prepare(&["run", "--after", "1", "More."]).start();
    has_begun(&tab, 2);
    let read = tab.sends(4, &prompt("codex", "s-1", "/"));
    assert!(read.contains("More."), "{read}");
    tab.says(5, "THREE");
    let again = again.finish();
    assert_eq!((again.code, again.stdout.as_str()), (Some(0), "THREE\n"));
    assert!(!again.stderr.contains("many from you"), "{}", again.stderr);
}

#[test]
fn an_idle_agent_gets_work_only_as_a_run() {
    let tab = answered();
    let child = name(&tab.sandbox, "s-1");
    let steer = tab.ork(&["run", "steer", "1", "Write."]);
    let reason = format!(
        "error: run 1 has ended and {child} is idle, so this would begin a new turn\nto have it do more: ork \
         run --after 1 '...'\n"
    );
    assert_eq!((steer.code, steer.stderr), (Some(1), reason));
    // One that its user keeps busy reads it on the way, and one that somebody waits for was allowed to.
    tab.sends(3, &prompt("codex", "s-1", "/"));
    assert_eq!(tab.ork(&["run", "steer", "1", "Hint."]).code, Some(0));
    assert!(tab.says(4, "").contains("Hint."));
}

#[test]
fn a_run_stays_as_long_as_its_session_is_open() {
    let tab = answered();
    let runs = tab.sandbox.ork_home().join("runs");
    let record = fs::read_to_string(runs.join("1/record.json")).unwrap();
    for id in 2..=100 {
        let other = record
            .replace("\"id\": 1", &format!("\"id\": {id}"))
            .replace("\"s-1\"", &format!("\"other-{id}\""));
        fs::create_dir(runs.join(id.to_string())).unwrap();
        fs::write(runs.join(format!("{id}/record.json")), other).unwrap();
    }
    tab.sandbox.script("bin/agy", "exit 1");
    let mut next = 101;
    let mut run_another = || {
        tab.ork(&["run", "--harness", "antigravity", "--model", "m-1", "x"]);
        assert!(runs.join(next.to_string()).exists());
        next += 1;
    };
    run_another();
    run_another();
    assert!(!runs.join("2").exists());
    let look = tab.ork(&["run", "follow", "1"]);
    assert_eq!(look.code, Some(0), "{}", look.stderr);
    tab.close();
    run_another();
    assert!(!runs.join("1").exists());
}

#[test]
fn an_agent_in_a_pane_can_hand_out_work_without_one() {
    let tab = Tab::new();
    let run = tab.hand(&[]);
    fs::create_dir_all(tab.sandbox.path("elsewhere")).unwrap();
    tab.sandbox.script(
        "bin/agy",
        "[ \"$ORK_RUN\" = quota ] && exit 1\n\
         echo '{\"event\":\"init\",\"conversation_id\":\"c\"}'\n\
         echo '{\"event\":\"result\",\"result\":{\"status\":\"SUCCESS\",\"response\":\"DONE\"}}'",
    );
    let hand = [
        "run", "--harness", "antigravity", "--model", "m-1", "--in", "elsewhere", "Do it.",
    ];
    let own = tab
        .core
        .attach(agent(&tab.sandbox, "codex", "s-1", &hand), "t12");
    let own = own.run();
    assert_eq!(
        (own.code, own.stdout.as_str()),
        (Some(0), "DONE\n"),
        "{}",
        own.stderr
    );
    // What it hands out has nothing to say to the one who waits for it.
    tab.says(2, "ONE");
    assert_eq!(run.finish().stdout, "ONE\n");
    assert_ne!(name(&tab.sandbox, CALLER), name(&tab.sandbox, "s-1"));
}

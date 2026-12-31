//! Where there is no agent in a pane, or none any more.

use std::fs;
use std::path::Path;

use serde_json::json;

use super::{PLACE, Tab};
use crate::support::Run;

const HAND: [&str; 7] = [
    "run", "--pane", "--harness", "codex", "--model", "m-1", "Fix it.",
];

/// Nothing was begun, and there is no trace of a run.
fn is_refused(tab: &Tab, run: &Run, reason: &str) {
    assert_eq!((run.code, run.stdout.as_str()), (Some(1), ""));
    assert_eq!(run.stderr, format!("error: {reason}\n"));
    assert_eq!(tab.core.spawned().len(), 0);
    assert!(!tab.sandbox.ork_home().join("runs").exists());
}

#[test]
fn a_pane_needs_a_tab_of_herdr() {
    let tab = Tab::new();
    let outside = tab.sandbox.ork(&HAND);
    let reason = "--pane needs Herdr, and this does not run in a terminal of it";
    is_refused(&tab, &outside, reason);

    tab.core.add_terminal("t2", None, Path::new("/"), None);
    let elsewhere = tab.core.attach(tab.sandbox.prepare(&HAND), "t2").run();
    let reason = "no pane for this: this terminal is in no tab of Herdr";
    is_refused(&tab, &elsewhere, reason);
}

#[test]
fn a_sandbox_that_keeps_the_caller_from_herdr_is_named_as_a_way_out() {
    let tab = Tab::new();
    let run = tab.sandbox.prepare(&HAND).env("HC_TERMINAL_ID", PLACE);
    let run = run.env("HC_TERMINAL_SOCKET", tab.sandbox.path("nowhere.sock"));
    let reason = "no pane for this: could not reach Herdr: No such file or directory (os error 2)\nIf \
                  that is not so outside of a sandbox, run this command there.";
    is_refused(&tab, &run.run(), reason);
}

#[test]
fn an_agent_in_a_pane_opens_no_other_one() {
    let tab = Tab::new();
    tab.core.set_label(PLACE, "ork.task", "4");
    let reason = "no pane for this: you work in a pane for run 4 already; tell the agent that handed you \
                  the task what you need from another one";
    is_refused(&tab, &tab.ork(&HAND), reason);
}

#[test]
fn a_key_does_not_go_through_herdr() {
    let tab = Tab::new();
    let run = tab.prepare(&HAND).env("CODEX_API_KEY", "k-123").run();
    let reason = "no pane for this: codex would use CODEX_API_KEY, and ork does not pass a secret on to \
                  Herdr\nleave out --pane, or unset that variable to use the login of codex";
    is_refused(&tab, &run, reason);
    let calls = format!("{:?}", tab.core.calls());
    assert!(!calls.contains("k-123"), "{calls}");

    tab.install("opencode", "opencode", "");
    let hand = [
        "run", "--pane", "--harness", "opencode", "--model", "x/m-1", "Fix it.",
    ];
    let run = tab.prepare(&hand).env("OPENROUTER_API_KEY", "k-123").run();
    let reason = "no pane for this: opencode would use OPENROUTER_API_KEY, and ork does not pass a secret \
                  on to Herdr\nleave out --pane, or unset that variable to use the login of opencode";
    is_refused(&tab, &run, reason);
}

#[test]
fn a_pane_is_on_this_machine() {
    let tab = Tab::new();
    let host = ["--on", "builder"];
    let reason = "--pane works only on this machine, beside the one that asks";
    is_refused(&tab, &tab.ork(&[&HAND[..], &host].concat()), reason);
    is_refused(&tab, &tab.ork(&[&host[..], &HAND].concat()), reason);
}

#[test]
fn a_pane_begins_with_a_new_session() {
    let tab = Tab::new();
    let run = tab.ork(&["run", "--pane", "--after", "1", "More."]);
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    let reason = "the argument '--pane' cannot be used with '--after <NUMBER>'";
    assert!(run.stderr.contains(reason), "{}", run.stderr);
}

#[test]
fn a_pane_that_does_not_open_leaves_a_run_that_says_so() {
    let tab = Tab::new();
    tab.core.refuse_to_run();
    let run = tab.ork(&HAND);
    let reason = "could not open a pane: core refused the request";
    assert_eq!(
        (run.code, run.stderr),
        (Some(1), format!("error: {reason}\n"))
    );
    let look = tab.ork(&["run", "follow", "1", "--json"]);
    assert!(look.stdout.contains(reason), "{}", look.stdout);
}

#[test]
fn nobody_goes_on_with_a_session_that_is_closed() {
    let tab = Tab::new();
    let run = tab.hand(&["--effort", "high"]);
    tab.close();
    let run = run.finish();
    assert_eq!((run.code, run.stdout.as_str()), (Some(1), ""));
    let end = ": its pane was closed before its turn was over\n";
    assert!(run.stderr.ends_with(end), "{}", run.stderr);

    let closed = "run 1 worked in a pane, and its session is closed\nfor a new one: ork run --pane \
                  --harness codex --model m-1 --effort high '...'\n";
    for arguments in [
        &["run", "--after", "1", "More."][..],
        &["run", "steer", "1", "More."],
    ] {
        let run = tab.ork(arguments);
        assert_eq!(
            (run.code, run.stderr),
            (Some(1), format!("error: {closed}"))
        );
    }
    let look = tab.ork(&["run", "follow", "1"]);
    assert_eq!((look.code, look.stderr.as_str()), (Some(1), closed));
    assert!(look.stdout.starts_with("it was told:"), "{}", look.stdout);
}

#[test]
fn a_session_in_a_pane_is_not_opened_a_second_time_for_a_question() {
    let tab = Tab::new();
    let run = tab.hand(&[]);
    tab.says(2, "ANSWER");
    assert_eq!(run.finish().code, Some(0));
    let ask = tab.ork(&["consult", "--after", "1", "Why?"]);
    assert_eq!(ask.code, Some(1));
    let start = "error: run 1 is still open in its pane, as ";
    assert!(ask.stderr.starts_with(start), "{}", ask.stderr);
    assert!(ask.stderr.ends_with("ork run --after 1 '...'\n"));
}

#[test]
fn a_session_on_another_account_is_not_waited_for() {
    let tab = Tab::new();
    // What starts the terminal can have variables that this command knows nothing of.
    tab.install("codex", "codex", "export CODEX_HOME=/elsewhere");
    let run = tab.hand(&[]).finish();
    assert_eq!((run.code, run.stdout.as_str()), (Some(1), ""));
    let reason = "its session is on the account of /elsewhere instead of ";
    assert!(run.stderr.contains(reason), "{}", run.stderr);
    // Nobody gives it more work either.
    for command in [&["run", "--after", "1"][..], &["run", "steer", "1"]] {
        let run = tab.ork(&[command, &["More."]].concat());
        assert_eq!(run.code, Some(1));
        assert!(run.stderr.starts_with(&format!("error: {reason}")));
    }
    assert!(!tab.sandbox.ork_home().join("runs/2").exists());
    assert!(!tab.says(2, "ANSWER").contains("More."));
}

#[test]
fn an_agent_in_a_pane_that_spends_credits_is_not_waited_for() {
    let tab = Tab::new();
    let logs = tab.sandbox.user_home().join(".codex/sessions/2026/12/23");
    fs::create_dir_all(&logs).unwrap();
    let limits = json!({
        "primary": { "used_percent": 100.0, "window_minutes": 10080, "resets_at": 1_798_322_518 },
        "credits": { "has_credits": true, "unlimited": false, "balance": "12.50" },
    });
    let line = json!({
        "type": "event_msg",
        "payload": { "type": "token_count", "rate_limits": limits },
    });
    fs::write(logs.join("rollout-150000-s-1.jsonl"), format!("{line}\n")).unwrap();
    let run = tab.hand(&[]).finish();
    assert_eq!((run.code, run.stdout.as_str()), (Some(1), ""));
    let reason = ": it began to spend credits; its session goes on in the pane\n";
    assert!(run.stderr.contains(reason), "{}", run.stderr);
    assert!(tab.is_open());
}

#[test]
fn a_text_that_would_not_arrive_is_refused_before_anything_begins() {
    let tab = Tab::new();
    let hand = [&HAND[..6], &["Review", "-"]].concat();
    let nul = "the task has a NUL character in it, and that ends an argument";
    is_refused(&tab, &tab.prepare(&hand).input("a\0b").run(), nul);
    let long = "the task has 100008 bytes, and 100000 fit into a pane; put it into a file and name that in \
                the task";
    let text = "x".repeat(100_000);
    is_refused(&tab, &tab.prepare(&hand).input(&text).run(), long);

    let run = tab.hand(&[]);
    tab.says(2, "ANSWER");
    assert_eq!(run.finish().code, Some(0));
    let long =
        "its reader would get 7214 bytes, and 6000 fit; put it into a file and send the path";
    for (text, reason) in [("a\0b", nul), (&"x".repeat(7000), long)] {
        let again = ["run", "--after", "1", "Review", "-"];
        let again = tab.prepare(&again).input(text).run();
        assert_eq!((again.code, again.stdout.as_str()), (Some(1), ""));
        assert!(again.stderr.contains(reason), "{}", again.stderr);
        assert!(!tab.sandbox.ork_home().join("runs/2").exists());
    }
}

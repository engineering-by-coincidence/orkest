//! How the wait for an agent in a pane ends, and whose words count as its answer.

use std::fs;

use serde_json::{Value, json};

use super::Tab;
use crate::harness::{event, name, prompt, stop};
use crate::support::{Run, wait_until};

fn claude() -> Tab {
    let tab = Tab::new();
    tab.install("claude-code", "claude", "");
    tab
}

/// The user leaves the session of the agent, and opens another one in the same pane.
fn opens_another(tab: &Tab, first: u32, how: &str, id: &str) {
    let source = json!({ "source": how });
    tab.sends(first, &event("Interrupt", "s-1", Value::Null));
    tab.sends(
        first + 1,
        &event("SessionEnd", "s-1", json!({ "reason": how })),
    );
    tab.sends(first + 2, &event("SessionStart", id, source));
}

/// The run knows the session of its agent.
fn is_known(tab: &Tab) {
    let record = tab.sandbox.ork_home().join("runs/1/record.json");
    wait_until("the run to know its session", || {
        fs::read_to_string(&record).is_ok_and(|it| it.contains("\"session\": \"s-1\""))
    });
}

fn has_failed(run: &Run, reason: &str) {
    assert_eq!((run.code, run.stdout.as_str()), (Some(1), ""));
    assert!(run.stderr.contains(reason), "{}", run.stderr);
}

#[test]
fn a_turn_that_fails_is_no_answer_whatever_was_said_before() {
    let tab = claude();
    let run = tab.hand_to("claude-code", &[]);
    assert_eq!(
        tab.ork(&["run", "steer", "1", "Also the tests."]).code,
        Some(0)
    );
    assert!(tab.says(2, "HALF").contains("Also the tests."));
    let failure = json!({ "error": "overloaded", "last_assistant_message": "API Error: 529" });
    tab.sends(3, &event("StopFailure", "s-1", failure));
    let run = run.finish();
    has_failed(&run, ": its turn failed: API Error: 529\n");
    let note = "to see what it said before that: ork run follow 1\n";
    assert!(run.stderr.contains(note), "{}", run.stderr);
    let look = tab.ork(&["run", "follow", "1"]).stdout;
    assert!(look.contains(" ago:\n\nHALF\n\nits turn failed "), "{look}");
    assert!(look.ends_with(" ago:\n\nAPI Error: 529\n"), "{look}");
}

#[test]
fn a_harness_that_tells_no_answer_still_tells_that_a_turn_failed() {
    let tab = Tab::new();
    tab.install("antigravity", "agy", "");
    let run = tab.hand_to("antigravity", &[]);
    let mut end = stop("antigravity", "s-1");
    end["terminationReason"] = json!("ERROR");
    tab.sends(2, &end);
    has_failed(&run.finish(), ": its turn failed: ERROR\n");
}

#[test]
fn a_turn_of_codex_that_fails_without_an_event_is_found_in_its_file() {
    let tab = Tab::new();
    let file = tab.sandbox.path("conversation.jsonl");
    let row = |payload: Value| json!({ "type": "event_msg", "payload": payload }).to_string();
    let begins = row(json!({ "type": "task_started" }));
    fs::write(&file, &begins).unwrap();
    let mut first = prompt("codex", "s-1", "/");
    first["transcript_path"] = json!(file);
    tab.write_event(1, &first);
    let run = tab.hand(&[]);
    let error = json!({ "message": "No such model.", "codex_error_info": "other" });
    let end = json!({ "type": "task_complete", "completed_at": 4_000_000_000_u64, "error": error });
    fs::write(&file, format!("{begins}\n{}\n", row(end))).unwrap();
    has_failed(&run.finish(), ": its turn failed: No such model.\n");

    // It is idle now, so a second try wakes it.
    let child = name(&tab.sandbox, "s-1");
    let again = tab.ork(&["run", "--after", "1", "--limit", "1s", "Again."]);
    let told = format!("{child} was idle, ");
    assert!(again.stderr.contains(&told), "{}", again.stderr);
}

#[test]
fn what_the_user_asks_meanwhile_does_not_replace_the_report() {
    let tab = claude();
    let run = tab.hand_to("claude-code", &[]);
    tab.says(2, "THE REPORT");
    tab.sends(3, &prompt("claude-code", "s-1", "/"));
    tab.says(4, "You are welcome.");
    let run = run.finish();
    assert_eq!(run.stdout, "THE REPORT\n\nYou are welcome.\n");
    assert_eq!(run.code, Some(0));
}

#[test]
fn another_conversation_in_the_pane_is_not_that_of_the_run() {
    let tab = claude();
    let run = tab.hand_to("claude-code", &[]);
    is_known(&tab);
    opens_another(&tab, 2, "resume", "s-9");
    let run = run.finish();
    let other = name(&tab.sandbox, "s-9");
    let reason = format!(
        "the pane shows another conversation than that of run 1, and {other} is its session now; its user \
         has cleared the earlier one or left it\n"
    );
    has_failed(&run, &reason);
    assert!(!run.stderr.contains("--after"), "{}", run.stderr);

    tab.sends(5, &event("UserPromptSubmit", "s-9", Value::Null));
    let last = json!({ "last_assistant_message": "PRIVATE" });
    tab.sends(6, &event("Stop", "s-9", last));
    let look = tab.ork(&["run", "follow", "1", "--json"]).stdout;
    let look: Value = serde_json::from_str(&look).unwrap();
    assert_eq!(
        [&look["answer"], &look["session"]],
        [&Value::Null, &json!("s-1")]
    );

    let way = format!("to write to that one: ork mail send {other} '...'\n");
    for command in [&["run", "--after", "1"][..], &["run", "steer", "1"]] {
        let run = tab.ork(&[command, &["More."]].concat());
        has_failed(&run, &format!("error: {reason}{way}"));
    }
    assert!(!tab.sandbox.ork_home().join("mail").exists());
}

#[test]
fn a_message_that_was_cleared_away_unread_has_no_answer() {
    let tab = claude();
    let run = tab.hand_to("claude-code", &[]);
    tab.says(2, "ONE");
    assert_eq!(run.finish().code, Some(0));
    // Its user has it do something else at the moment.
    tab.sends(3, &prompt("claude-code", "s-1", "/"));
    let again = tab.prepare(&["run", "--after", "1", "SECOND TASK"]).start();
    let mail = tab.sandbox.ork_home().join("mail");
    wait_until("the message", || mail.exists());
    opens_another(&tab, 4, "clear", "s-2");
    let reason = "the pane shows another conversation than that of run 2, and ";
    has_failed(&again.finish(), reason);
}

#[test]
fn a_session_inside_the_turn_of_the_agent_does_not_speak_for_it() {
    let tab = claude();
    let run = tab.hand_to("claude-code", &[]);
    is_known(&tab);
    let start = json!({ "source": "startup" });
    let last = json!({ "last_assistant_message": "NESTED" });
    tab.sends(2, &event("SessionStart", "s-9", start));
    tab.sends(3, &event("UserPromptSubmit", "s-9", Value::Null));
    tab.sends(4, &event("Stop", "s-9", last));
    tab.sends(5, &event("SessionEnd", "s-9", json!({ "reason": "other" })));
    tab.says(6, "MINE");
    let run = run.finish();
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), "MINE\n"));
}

#[test]
fn an_agent_that_begins_after_the_wait_is_still_heard() {
    let tab = Tab::new();
    fs::remove_file(tab.sandbox.path("event-1")).unwrap();
    let hand = [
        "run", "--pane", "--harness", "codex", "--model", "m-1", "--limit", "1s", "Fix it.",
    ];
    let run = tab.ork(&hand);
    has_failed(
        &run,
        ": its time was up, but its session goes on in the pane",
    );
    tab.sends(1, &prompt("codex", "s-1", "/"));
    // The first session there is that of the run, and no other one.
    let last = json!({ "last_assistant_message": "PRIVATE" });
    tab.sends(2, &event("Stop", "s-9", last));
    tab.says(3, "LATE");
    let look = tab.ork(&["run", "follow", "1", "--json"]).stdout;
    let look: Value = serde_json::from_str(&look).unwrap();
    assert_eq!(
        [&look["answer"], &look["session"]],
        [&json!("LATE"), &json!("s-1")]
    );
}

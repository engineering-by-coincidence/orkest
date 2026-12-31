//! What a run writes down for those who look on: each event with its kind, beside the same log.

use std::fs;

use ork_delegation::{Event, Live, Overview, Runs, Standing, State, Story, What};
use serde_json::Value;

use super::{GIVEN_UP, HAND};
use crate::support::{Sandbox, wait_until};
use crate::worker::{WORKERS, busy, codex, install, print, wait_for_words};

/// What each worker prints that thinks, says something in as many parts as its CLI makes of it, uses
/// a tool that refuses, and answers. Then the line for the use of that tool.
const STREAMS: [(&str, &str); 5] = [
    (
        r#"{"type":"assistant","session_id":"s-1","message":{"content":[{"type":"thinking","thinking":" Look closely.\n"},{"type":"text","text":"Found it.\n\nNext: a fix\n"},{"type":"tool_use","name":"Edit","input":{"file_path":"/a.txt"}}]}}
{"type":"user","message":{"content":[{"type":"tool_result","is_error":true,"content":"denied"}]}}
{"type":"assistant","message":{"content":[{"type":"text","text":"ANSWER"}]}}
{"type":"result","subtype":"success","is_error":false,"result":"ANSWER"}"#,
        "Edit /a.txt",
    ),
    (
        r#"{"type":"thread.started","thread_id":"s-1"}
{"type":"item.completed","item":{"type":"reasoning","text":"Look closely."}}
{"type":"item.completed","item":{"type":"agent_message","text":"Found it.\n\nNext: a fix"}}
{"type":"item.started","item":{"type":"command_execution","command":"rm a.txt"}}
{"type":"item.completed","item":{"type":"command_execution","status":"declined","aggregated_output":"denied"}}
{"type":"item.completed","item":{"type":"agent_message","text":"ANSWER"}}
{"type":"turn.completed"}"#,
        "command_execution rm a.txt",
    ),
    (
        r#"{"event":"init","conversation_id":"s-1"}
{"event":"step_update","step_update":{"state":"ACTIVE","step_type":"thinking","thinking_delta":"Look "}}
{"event":"step_update","step_update":{"state":"DONE","step_type":"thinking","thinking_delta":"closely."}}
{"event":"step_update","step_update":{"state":"ACTIVE","step_type":"agent_response","text_delta":"Found it.\n\nNe"}}
{"event":"step_update","step_update":{"state":"DONE","step_type":"agent_response","text_delta":"xt: a fix"}}
{"event":"step_update","step_update":{"state":"ACTIVE","step_type":"tool","tool_name":"write_file","tool_info":{"parameters":{"Path":"/a.txt"}}}}
{"event":"step_update","step_update":{"state":"ERROR","step_type":"tool","tool_name":"write_file","tool_info":{"error":{"message":"denied"}}}}
{"event":"step_update","step_update":{"state":"DONE","step_type":"agent_response","text_delta":"ANSWER"}}
{"event":"result","result":{"status":"SUCCESS","response":"ANSWER"}}"#,
        "write_file /a.txt",
    ),
    (
        r#"{"type":"reasoning","sessionID":"s-1","part":{"type":"reasoning","text":"Look closely."}}
{"type":"text","sessionID":"s-1","part":{"text":"Found it.\n\nNext: a fix"}}
{"type":"tool_use","sessionID":"s-1","part":{"tool":"edit","state":{"status":"error","input":{"path":"/a.txt"},"error":"denied"}}}
{"type":"text","sessionID":"s-1","part":{"text":"ANSWER"}}
{"type":"step_finish","sessionID":"s-1","part":{"reason":"stop"}}"#,
        "edit /a.txt",
    ),
    (
        r#"{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"Look "}}}}
{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"closely."}}}}
{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Found it.\n\nNe"}}}}
{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"xt: a fix"}}}}
{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"tool_call","title":"Write File","rawInput":{"path":"/a.txt"}}}}
{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"tool_call_update","status":"failed","content":[{"type":"content","content":{"type":"text","text":"denied"}}]}}}
{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ANSWER"}}}}
{"type":"runFinished","data":{"sessionId":"s-1","status":"success","stopReason":"end_turn"}}"#,
        "Write File /a.txt",
    ),
];

pub(super) fn events(sandbox: &Sandbox, run: u32) -> Vec<Event> {
    let watch = Runs::new(&sandbox.ork_home()).watch(run);
    let seen = watch.and_then(|mut watch| watch.look());
    seen.expect("the run can be watched").events
}

fn whats(sandbox: &Sandbox) -> Vec<What> {
    let events = events(sandbox, 1).into_iter();
    events.map(|event| event.what).collect()
}

/// What there is to see of a run, while the gate says this.
pub(super) fn overview(sandbox: &Sandbox, run: u32, live: &[Live]) -> Overview {
    let runs = Runs::new(&sandbox.ork_home());
    let record = runs.find(run).expect("the run has a record");
    let mut story = Story::default();
    for event in events(sandbox, run) {
        story.add(event);
    }
    story.overview(&runs.standing(&record), record.started, live)
}

fn log(sandbox: &Sandbox) -> String {
    let path = sandbox.ork_home().join("runs/1/log.txt");
    fs::read_to_string(path).expect("the run has a log")
}

/// The log without its times, which can differ by a second.
fn untimed(log: &str) -> String {
    let lines = log.split_inclusive('\n');
    lines.map(|line| line.get(6..).unwrap_or(line)).collect()
}

fn said(text: &str) -> What {
    What::Said(text.to_owned())
}

#[test]
fn every_harness_writes_down_its_events_beside_an_unchanged_log() {
    for ((harness, program, _), (output, call)) in WORKERS.into_iter().zip(STREAMS) {
        let sandbox = Sandbox::new();
        install(&sandbox, program, &print(output));
        let hand = [
            "run", "--harness", harness, "--model", "m-1", "Fix", "it.", "--json",
        ];
        let run = sandbox.ork(&hand);
        assert_eq!(run.code, Some(0), "{harness}: {}", run.stderr);
        let expected = [
            What::Thought("Look closely.".to_owned()),
            said("Found it.\n\nNext: a fix"),
            What::Did(call.to_owned()),
            What::Failed("denied".to_owned()),
            said("ANSWER"),
        ];
        assert_eq!(whats(&sandbox), expected, "{harness}");
        let text = format!(
            "thinking: Look closely.\nFound it.\n\nNext: a fix\n- {call}\n! denied\nANSWER\n"
        );
        assert_eq!(untimed(&log(&sandbox)), text, "{harness}");
        // Whoever follows in a pipe sees the log and no more, and a report has no events.
        let followed = sandbox.ork(&["run", "follow", "1"]);
        assert_eq!(followed.stdout, log(&sandbox), "{harness}");
        let report = sandbox.ork(&["run", "follow", "1", "--json"]).stdout;
        assert_eq!(report, run.stdout, "{harness}");
        assert!(!report.contains("Found it."), "{harness}: {report}");

        let seen = overview(&sandbox, 1, &[]);
        assert_eq!(seen.state, State::Answered);
        assert_eq!(seen.latest.unwrap().text, "ANSWER");
        assert_eq!((seen.next, seen.trouble), (None, None));
    }
}

#[test]
fn an_event_has_the_time_of_its_entry_in_the_log() {
    let words = WORKERS[1].2.replace("ANSWER", "I look.");
    let sandbox = codex(&format!("/bin/sleep 1.1\n{}", print(&words)));
    assert_eq!(sandbox.ork(&HAND).code, Some(0));
    let record = Runs::new(&sandbox.ork_home()).find(1).unwrap();
    let after = events(&sandbox, 1)[0].at - record.started;
    assert!((1..59).contains(&after), "{after}");
    // The run began within a second, so the clock can be one ahead of the time that has gone by.
    let entry = |seconds: u64| format!(" 0:{seconds:02} I look.\n");
    let entries = [entry(after), entry(after - 1)];
    assert!(
        entries.contains(&log(&sandbox)),
        "{after}: {}",
        log(&sandbox)
    );
    // Another program can read it as well.
    let line = fs::read_to_string(sandbox.ork_home().join("runs/1/events.jsonl")).unwrap();
    let event: Value = serde_json::from_str(line.trim_end()).unwrap();
    assert_eq!(event["said"], "I look.");
    assert_eq!(event["at"], record.started + after);
}

#[test]
fn a_worker_that_says_nothing_has_events_that_say_nothing() {
    let sandbox = Sandbox::new();
    let output = r#"{"type":"system","subtype":"init","session_id":"s-1"}
{"type":"result","subtype":"success","is_error":false,"result":"ANSWER"}"#;
    install(&sandbox, "claude", &print(output));
    let run = sandbox.ork(&[
        "run", "--harness", "claude-code", "--model", "m-1", "Fix it.",
    ]);
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), "ANSWER\n"));
    let path = sandbox.ork_home().join("runs/1/events.jsonl");
    assert_eq!(fs::read_to_string(path).unwrap(), "");
    let seen = overview(&sandbox, 1, &[]);
    assert_eq!((seen.state, seen.latest), (State::Answered, None));
    assert_eq!((seen.points, seen.earlier), (vec![], 0));
}

#[test]
fn whoever_watches_sees_the_events_of_a_run_that_goes_on() {
    let sandbox = busy();
    let run = sandbox.prepare(&HAND).start();
    wait_for_words(&sandbox);
    let runs = Runs::new(&sandbox.ork_home());
    let mut watch = runs.watch(1).unwrap();
    let first = watch.look().unwrap();
    let whats = |events: Vec<Event>| events.into_iter().map(|it| it.what).collect::<Vec<_>>();
    assert_eq!(
        (whats(first.events), first.goes_on),
        (vec![said("I look.")], true)
    );
    assert_eq!(runs.standing(&runs.find(1).unwrap()), Standing::GoesOn);

    let steer = sandbox.ork(&["run", "steer", "1", "Use", "tabs."]);
    assert_eq!(steer.code, Some(0), "{}", steer.stderr);
    assert_eq!(run.finish().code, Some(0));
    let mut rest = Vec::new();
    wait_until("the end of the run", || {
        let seen = watch.look().unwrap();
        rest.extend(seen.events);
        !seen.goes_on
    });
    // The words around it are for the worker. Whoever looks on wants to know what was added.
    let told = What::Told("Use tabs.".to_owned());
    assert_eq!(whats(rest), [told, said("ANSWER")]);
    let log = log(&sandbox);
    let words = "You were interrupted because the other agent has something to add. ";
    assert!(log.contains(&format!(" > {words}")), "{log}");
    assert!(log.contains("\n\n      Use tabs.\n"), "{log}");
}

#[test]
fn what_a_worker_reads_after_a_refusal_is_an_event_too() {
    let sandbox = Sandbox::new();
    let work = format!(
        "case \"$*\" in *s-1*)\n{}\nexit;; esac\n{}",
        print(WORKERS[2].2),
        print(GIVEN_UP)
    );
    install(&sandbox, "agy", &work);
    let hand = [
        "run", "--harness", "antigravity", "--model", "m-1", "Fix it.",
    ];
    let run = sandbox.ork(&hand);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let whats = whats(&sandbox);
    let [.., failed, told, answer] = whats.as_slice() else {
        panic!("{whats:?}");
    };
    assert_eq!(
        (failed, answer),
        (&What::Failed("denied".to_owned()), &said("ANSWER"))
    );
    let is_refusal = |text: &str| text.starts_with("What you tried last was refused");
    assert!(
        matches!(told, What::Told(text) if is_refusal(text)),
        "{told:?}"
    );
}

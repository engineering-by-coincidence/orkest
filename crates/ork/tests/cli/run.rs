//! ork run, and what others can do about a worker while it works.

mod allowance;
mod events;
mod jobs;
mod pane;
mod steer;
mod view;
mod worktree;

use std::ffi::OsStr;
use std::fs;
use std::thread::sleep;
use std::time::Duration;

use serde_json::Value;

use crate::harness::{agent, name, prompt, send};
use crate::support::{Sandbox, assert_snapshot, wait_until};
use crate::worker::{WORKERS, answering, busy, call, codex, install, print, wait_for_words};

/// What someone does who has work for Codex.
const HAND: [&str; 7] = ["run", "--harness", "codex", "--model", "m-1", "Fix", "it."];

/// What the log says, without the times in it.
fn words(log: &str) -> Vec<&str> {
    log.lines().map(|line| &line[6..]).collect()
}

#[test]
fn each_harness_gets_a_task_in_its_own_way() {
    let mut calls = Vec::new();
    for (harness, program, output) in WORKERS {
        let sandbox = Sandbox::new();
        install(&sandbox, program, &print(output));
        let run = sandbox.ork(&["run", "--harness", harness, "--model", "m-1", "Fix", "it."]);
        assert_eq!((run.code, run.stdout.as_str()), (Some(0), "ANSWER\n"));
        calls.push(call(&sandbox).show());
    }
    assert_snapshot("run.txt", &calls.join("\n"));
}

#[test]
fn new_worker_threads_lead_with_a_short_topic_and_keep_the_full_instructions() {
    for (kind, role) in [("run", "Task"), ("consult", "Question")] {
        let sandbox = answering();
        let task = "Check   parser recovery\n\nInclude malformed input.";
        let run = sandbox.ork(&[kind, "--harness", "codex", "--model", "m-1", task]);
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        let input = call(&sandbox).input;
        assert!(input.starts_with(&format!("{role} · Check parser recovery\n\nAnother agent")));
        assert!(input.ends_with(task));
    }
}

#[test]
fn a_worker_starts_where_it_was_told_to() {
    let sandbox = Sandbox::new();
    let (other, places) = (sandbox.path("other"), sandbox.path("places"));
    fs::create_dir(&other).unwrap();
    let answer = print(WORKERS[1].2);
    let note = format!("/bin/pwd -P >> '{}'\n{answer}", places.display());
    install(&sandbox, "codex", &note);
    let first = [&HAND[..], &["--in", "other"]].concat();
    for arguments in [&first[..], &["run", "--after", "1", "Go on."]] {
        let run = sandbox.ork(arguments);
        assert_eq!(run.code, Some(0), "{}", run.stderr);
    }
    let other = fs::canonicalize(other).unwrap().display().to_string();
    let places = fs::read_to_string(places).unwrap();
    assert_eq!(places, format!("{other}\n{other}\n"));
}

#[test]
fn a_question_can_come_after_a_task_and_the_other_way_round() {
    let sandbox = answering();
    assert_eq!(sandbox.ork(&HAND).code, Some(0));
    let steps = [
        (
            ["consult", "--after", "1", "Why?"],
            "Another agent asks you the question",
            "read-only",
        ),
        (
            ["run", "--after", "2", "Do it."],
            "Another agent gives you the task",
            "workspace-write",
        ),
        // One who has the rules already needs no more than this.
        (
            ["run", "--after", "3", "Go on."],
            "Go on.",
            "workspace-write",
        ),
    ];
    for (arguments, start, mode) in steps {
        let run = sandbox.ork(&arguments);
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        let call = call(&sandbox);
        assert!(call.input.starts_with(start), "{}", call.input);
        assert!(call.words.contains("resume s-1"), "{}", call.words);
        assert!(call.words.contains(mode), "{}", call.words);
    }
}

/// Antigravity ends a turn like this when it refuses something, whatever its agent was about to do.
const GIVEN_UP: &str = r#"{"event":"init","conversation_id":"s-1"}
{"event":"step_update","step_update":{"state":"DONE","step_type":"agent_response","text_delta":"I look."}}
{"event":"step_update","step_update":{"state":"ACTIVE","step_type":"tool","tool_name":"read_file","tool_info":{"parameters":{"Path":"/.git"}}}}
{"event":"step_update","step_update":{"state":"ERROR","step_type":"tool","tool_name":"read_file","tool_info":{"error":{"message":"denied"}}}}
{"event":"result","result":{"status":"SUCCESS","response":"I look.","denied_actions":[{"action":"read_file"}]}}"#;

#[test]
fn a_refusal_is_not_the_end_of_the_work() {
    for (refusals, turns, code, answer) in [(2, 3, 0, "ANSWER\n"), (99, 11, 1, "")] {
        let sandbox = Sandbox::new();
        let count = sandbox.path("count").display().to_string();
        let work = format!(
            "echo >> '{count}'\nif [ $(/usr/bin/wc -l < '{count}') -le {refusals} ]; then\n{}\nexit\nfi\n{}",
            print(GIVEN_UP),
            print(WORKERS[2].2)
        );
        install(&sandbox, "agy", &work);
        let hand = [
            "run", "--harness", "antigravity", "--model", "m-1", "Do it.",
        ];
        let run = sandbox.ork(&hand);
        assert_eq!((run.code, run.stdout.as_str()), (Some(code), answer));
        let is_refused = run.stderr.contains(": it was refused read_file\n");
        assert_eq!(is_refused, answer.is_empty(), "{}", run.stderr);

        assert_eq!(fs::read_to_string(count).unwrap().lines().count(), turns);
        let call = call(&sandbox);
        assert!(call.words.contains("--conversation s-1"), "{}", call.words);
        let text = "What you tried last was refused";
        assert!(call.input.contains(text), "{}", call.input);
        let log = sandbox.ork(&["run", "follow", "1"]).stdout;
        assert_eq!(log.matches(&format!("> {text}")).count(), turns - 1);
    }
}

#[test]
fn whoever_hands_out_a_task_learns_how_to_reach_the_worker() {
    let run = answering().ork(&HAND);
    let notes: Vec<_> = run.stderr.lines().collect();
    assert!(notes[0].starts_with("run 1: codex m-1, on the account of "));
    let others = [
        "to watch it: ork run follow 1",
        "to tell it something: ork run steer 1 '...'",
    ];
    assert_eq!(notes[1..3], others);
    assert!(notes[3].starts_with("run 1 ended after "), "{}", notes[3]);
    assert_eq!(notes[4..], ["to go on with it: ork run --after 1 '...'"]);
}

#[test]
fn whoever_follows_sees_what_the_worker_does() {
    let (start, end) = (
        r#"{"type":"thread.started","thread_id":"s-1"}
{"type":"item.completed","item":{"type":"agent_message","text":"I look.\n\nNow."}}"#,
        r#"{"type":"item.started","item":{"type":"command_execution","command":"ls"}}
{"type":"item.completed","item":{"type":"agent_message","text":"ANSWER"}}
{"type":"turn.completed"}"#,
    );
    let sandbox = Sandbox::new();
    let go = sandbox.path("go");
    let wait = format!("until [ -e '{}' ]; do /bin/sleep 0.05; done", go.display());
    let work = [print(start), wait, print(end)].join("\n");
    install(&sandbox, "codex", &work);
    let run = sandbox.prepare(&HAND).start();
    wait_for_words(&sandbox);

    let onlooker = sandbox.prepare(&["run", "follow", "1"]).converse();
    let seen = [onlooker.hear(), onlooker.hear(), onlooker.hear()];
    assert_eq!(words(&seen[0]), ["I look."]);
    assert_eq!(seen[1..], ["", "      Now."]);
    fs::write(go, "").unwrap();
    assert_eq!(words(&onlooker.hear()), ["- command_execution ls"]);
    assert_eq!(words(&onlooker.hear()), ["ANSWER"]);
    assert_eq!(run.finish().stdout, "ANSWER\n");

    // It works as well when all is over.
    let run = sandbox.ork(&["run", "follow", "1"]);
    assert_eq!((run.code, run.stdout.lines().count()), (Some(0), 5));
    assert!(
        run.stderr.starts_with("run 1 ended after "),
        "{}",
        run.stderr
    );
    let run = sandbox.ork(&["run", "follow", "1", "--json"]);
    let report: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!(
        (&report["id"], &report["answer"]),
        (&1.into(), &"ANSWER".into())
    );
}

#[test]
fn a_worker_can_be_told_something_while_it_works() {
    let sandbox = busy();
    let run = sandbox.prepare(&HAND).start();
    wait_for_words(&sandbox);
    let steer = sandbox.prepare(&["run", "steer", "1", "Use", "these:", "-"]);
    let steer = steer.input("tabs\n").run();
    let taken = "run 1 was interrupted, and goes on with that\n";
    assert_eq!((steer.code, steer.stderr.as_str()), (Some(0), taken));
    assert_eq!(run.finish().stdout, "ANSWER\n");
    assert!(sandbox.path("stopped").exists());
    let call = call(&sandbox);
    assert!(call.words.contains("resume s-1"), "{}", call.words);
    assert!(call.input.starts_with("You were interrupted "));
    assert!(call.input.ends_with("\n\nUse these:\n\ntabs"));
    let log = sandbox.ork(&["run", "follow", "1"]).stdout;
    assert!(log.contains(" > You were interrupted "), "{log}");

    let steer = sandbox.ork(&["run", "steer", "1", "Stop."]);
    let late = "error: run 1 has ended\nto go on with it: ork run --after 1 '...'\n";
    assert_eq!((steer.code, steer.stderr.as_str()), (Some(1), late));
}

#[test]
fn nobody_else_goes_on_with_a_conversation_meanwhile() {
    let sandbox = busy();
    let run = sandbox.prepare(&HAND).start();
    wait_for_words(&sandbox);
    let other = sandbox.ork(&["consult", "--after", "1", "Why?"]);
    let refusal = "error: run 1 goes on with that at the moment\n\
                   to tell it something: ork run steer 1 '...'\n";
    assert_eq!((other.code, other.stderr.as_str()), (Some(1), refusal));
    drop(run);
    wait_until("the end of the worker", || sandbox.path("stopped").exists());
}

#[test]
fn a_worker_that_hears_no_interrupt_does_not_outlive_its_run_either() {
    let sandbox = Sandbox::new();
    let (process, told) = (sandbox.path("process"), sandbox.path("told"));
    let words = r#"{"type":"thread.started","thread_id":"s-1"}
{"type":"item.completed","item":{"type":"agent_message","text":"I look."}}"#;
    // This goes on for forty seconds, also when it is told to end.
    let work = format!(
        "echo $$ > '{}'\ntrap 'echo > \"{}\"' TERM\n{}\ni=0; while [ $((i += 1)) -le 200 ]; do /bin/sleep \
         0.2; done",
        process.display(),
        told.display(),
        print(words)
    );
    install(&sandbox, "codex", &work);
    // A shell starts a command like this when it goes on without it, and a worker takes that over.
    let start = "trap '' INT; exec \"$0\" \"$@\"";
    let start = ["-c", start, env!("CARGO_BIN_EXE_ork")];
    let run = sandbox.program("/bin/sh", &[&start[..], &HAND].concat());
    let run = run.start();
    wait_for_words(&sandbox);
    drop(run);

    // The second signal comes after ten seconds, and the last one after three more.
    sleep(Duration::from_secs(5));
    assert!(!told.exists(), "the worker had no time to end by itself");
    wait_until("the second signal", || told.exists());
    let id = fs::read_to_string(process).unwrap();
    wait_until("the end of the worker", || {
        sleep(Duration::from_millis(100));
        let probe = sandbox.program("/bin/kill", &["-0", id.trim()]).run();
        probe.code != Some(0)
    });
}

#[test]
fn of_several_at_the_same_time_only_one_goes_on_with_a_conversation() {
    let slow = format!("/bin/sleep 0.3\n{}", print(WORKERS[1].2));
    let sandbox = codex(&slow);
    assert_eq!(sandbox.ork(&HAND).code, Some(0));
    let again = ["run", "--after", "1", "Go on."];
    let all = [(); 6].map(|()| sandbox.prepare(&again).start());
    let codes = all.map(|run| run.finish().code);
    let successes = codes.iter().filter(|code| **code == Some(0)).count();
    assert_eq!(successes, 1, "{codes:?}");
}

#[test]
fn a_run_goes_on_with_the_same_account_only() {
    let sandbox = answering();
    assert_eq!(sandbox.ork(&HAND).code, Some(0));
    let key = [("CODEX_API_KEY", OsStr::new("k"))];
    let run = sandbox.ork_with(&["run", "--after", "1", "Go on."], &key);
    let refusal = format!(
        "error: run 1 was on the account of {}/.codex, and would go on with that of CODEX_API_KEY\n",
        sandbox.user_home().display()
    );
    assert_eq!((run.code, run.stderr), (Some(1), refusal));
}

#[test]
fn what_a_worker_leaves_behind_does_not_hold_up_its_answer() {
    // This goes on for half a minute, or until nobody reads it any more.
    let noise = "(i=0; while [ $((i += 1)) -le 1500 ]; do echo noise; /bin/sleep 0.02; done) &";
    let sandbox = codex(&format!("{}\n{noise}", print(WORKERS[1].2)));
    let run = sandbox.ork(&HAND);
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), "ANSWER\n"));
}

#[test]
fn a_run_is_in_the_status_while_it_goes_on() {
    let sandbox = busy();
    send(&sandbox, "claude-code", &prompt("claude-code", "s-0", "/"));
    let caller = name(&sandbox, "s-0");
    let run = agent(&sandbox, "claude-code", "s-0", &HAND).start();
    wait_for_words(&sandbox);
    let status = |arguments: &[&str]| sandbox.ork(&[&["status"], arguments].concat()).stdout;
    let text = status(&[]);
    let row = text
        .lines()
        .find(|line| line.starts_with("run 1 "))
        .unwrap();
    let row: Vec<_> = row
        .split("  ")
        .map(str::trim)
        .filter(|it| !it.is_empty())
        .collect();
    assert!(row[1].starts_with("working "), "{row:?}");
    assert_eq!(row[2..4], ["codex", "m-1"]);
    assert_eq!(row[5], format!("a task from {caller}"));
    let report: Value = serde_json::from_str(&status(&["--json"])).unwrap();
    let runs = &report["runs"];
    assert_eq!(
        (&runs[0]["kind"], &runs[0]["caller"]),
        (&"run".into(), &caller.into())
    );

    assert_eq!(sandbox.ork(&["run", "steer", "1", "Go on."]).code, Some(0));
    assert_eq!(run.finish().code, Some(0));
    assert!(!status(&[]).contains("run 1"));
}

#[test]
fn a_task_can_begin_like_a_command() {
    let sandbox = answering();
    let follow = [&HAND[..5], &["follow", "1", "of", "them"]].concat();
    assert_eq!(sandbox.ork(&follow).code, Some(0));
    assert!(call(&sandbox).input.ends_with("\n\nfollow 1 of them"));
}

#[test]
fn a_run_that_could_not_start_says_so_later_as_well() {
    let sandbox = answering();
    fs::write(sandbox.path("bin/codex"), "#!/nowhere\n").unwrap();
    let reason = "could not start it: No such file or directory (os error 2)";
    let run = sandbox.ork(&HAND);
    let error = format!("\nerror: {reason}\n");
    assert_eq!(run.code, Some(1));
    assert!(run.stderr.ends_with(&error), "{}", run.stderr);

    let run = sandbox.ork(&["run", "follow", "1", "--json"]);
    let report: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!((run.code, &report["failure"]), (Some(1), &reason.into()));
    let time = report["seconds"].as_u64().unwrap();
    let outcome = format!("error: run 1 failed after {time}s: {reason}\n");
    assert_eq!(run.stderr, outcome);
}

#[test]
fn an_answer_does_not_command_the_terminal() {
    let answer = "\x1b]0;title\x07\x1b[31mred\u{9b}2J\n\tdone";
    let quoted = Value::from(answer).to_string();
    let output = WORKERS[1].2.replace("ANSWER", quoted.trim_matches('"'));
    let sandbox = codex(&print(&output));
    let run = sandbox.ork(&HAND);
    let expected = "]0;title[31mred2J\n\tdone\n";
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), expected));
    let log = sandbox.ork(&["run", "follow", "1"]).stdout;
    assert!(log.contains("]0;title[31mred"), "{log:?}");
    let run = sandbox.ork(&["run", "follow", "1", "--json"]);
    let report: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!(report["answer"], answer);
}

#[test]
fn a_store_that_is_damaged_is_an_error_with_a_reason() {
    let sandbox = answering();
    assert_eq!(sandbox.ork(&HAND).code, Some(0));
    let log = sandbox.ork_home().join("runs/1/log.txt");
    fs::remove_file(&log).unwrap();
    let run = sandbox.ork(&["run", "follow", "1"]);
    let reason = "No such file or directory (os error 2)";
    let error = format!(
        "error: could not look up the state: {}: {reason}\n",
        log.display()
    );
    assert_eq!((run.code, run.stderr), (Some(1), error));

    let last = sandbox.ork_home().join("runs/4294967295");
    fs::create_dir(&last).unwrap();
    let run = sandbox.ork(&HAND);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    let error = format!("{}: File exists (os error 17)\n", last.display());
    assert!(run.stderr.ends_with(&error), "{}", run.stderr);
}

#[test]
fn a_run_that_nobody_knows_is_refused() {
    let sandbox = codex("");
    for arguments in [&["run", "follow", "7"][..], &["run", "steer", "7", "Stop."]] {
        let run = sandbox.ork(arguments);
        let refusal = "error: there is no run 7, or not any more\n";
        assert_eq!((run.code, run.stderr.as_str()), (Some(1), refusal));
    }
    assert_eq!(sandbox.ork(&["run"]).code, Some(2));
}

#[test]
fn follow_shows_thinking_for_every_harness_and_keeps_it_out_of_the_answer() {
    let streams = [
        (
            "claude-code",
            "claude",
            r#"{"type":"assistant","session_id":"s-1","message":{"content":[{"type":"thinking","thinking":"Inspecting.\nCarefully."},{"type":"text","text":"ANSWER"}]}}
{"type":"result","subtype":"success","is_error":false,"session_id":"s-1","result":"ANSWER"}"#,
        ),
        (
            "codex",
            "codex",
            r#"{"type":"thread.started","thread_id":"s-1"}
{"type":"item.completed","item":{"type":"reasoning","text":"Checking edge cases."}}
{"type":"item.completed","item":{"type":"agent_message","text":"ANSWER"}}
{"type":"item.completed","item":{"type":"reasoning","text":"Trailing thought."}}
{"type":"turn.completed"}"#,
        ),
        (
            "antigravity",
            "agy",
            r#"{"event":"init","conversation_id":"s-1"}
{"event":"step_update","step_update":{"state":"DONE","step_type":"thinking","thinking_delta":"Planning."}}
{"event":"step_update","step_update":{"state":"DONE","step_type":"agent_response","text_delta":"ANSWER"}}
{"event":"result","result":{"status":"SUCCESS","response":"ANSWER"}}"#,
        ),
        (
            "opencode",
            "opencode",
            r#"{"type":"reasoning","sessionID":"s-1","part":{"type":"reasoning","text":"Weighing options."}}
{"type":"text","sessionID":"s-1","part":{"type":"text","text":"ANSWER"}}
{"type":"reasoning","sessionID":"s-1","part":{"type":"reasoning","text":"Final check."}}
{"type":"step_finish","sessionID":"s-1","part":{"reason":"stop"}}"#,
        ),
        (
            "kiro",
            "kiro-cli",
            r#"{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"Reading."}}}}
{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ANSWER"}}}}
{"type":"runFinished","data":{"sessionId":"s-1","status":"success","stopReason":"end_turn"}}"#,
        ),
    ];
    for (harness, program, output) in streams {
        let sandbox = Sandbox::new();
        install(&sandbox, program, &print(output));
        let run = sandbox.ork(&["run", "--harness", harness, "--model", "m-1", "Fix", "it."]);
        assert_eq!(
            (run.code, run.stdout.as_str()),
            (Some(0), "ANSWER\n"),
            "{harness}: {}",
            run.stderr
        );
        let followed = sandbox.ork(&["run", "follow", "1"]).stdout;
        let lines = words(&followed);
        assert!(
            lines.iter().any(|line| line.starts_with("thinking: ")),
            "{harness}: {followed}"
        );
        assert!(lines.contains(&"ANSWER"), "{harness}: {followed}");
    }
}

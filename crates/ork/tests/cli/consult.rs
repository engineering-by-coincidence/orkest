//! ork consult, with programs that answer as the real CLIs do.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::path::Path;

use serde_json::Value;

use crate::harness::{HARNESSES, agent, command, name, prompt, send, sessions};
use crate::support::{Run, Sandbox, assert_snapshot, wait_until};
use crate::worker::{WORKERS, call, install, print};

/// What someone does who asks Codex.
const ASK: [&str; 6] = ["consult", "--harness", "codex", "--model", "m-1", "Why?"];

/// Codex, whose program does this.
fn codex(then: &str) -> Sandbox {
    let sandbox = Sandbox::new();
    install(&sandbox, "codex", then);
    sandbox
}

/// Codex, whose answer is ANSWER.
fn answering() -> Sandbox {
    codex(&print(WORKERS[1].2))
}

/// The lines about a run, which leave standard output to the answer.
fn notes(run: &Run) -> Vec<&str> {
    run.stderr.lines().collect()
}

#[test]
fn each_harness_is_asked_in_its_own_way() {
    let mut calls = Vec::new();
    for (harness, program, output) in WORKERS {
        let sandbox = Sandbox::new();
        install(&sandbox, program, &print(output));
        let question = [
            "consult", "--harness", harness, "--model", "m-1", "--effort", "high", "Why?",
        ];
        let again = ["consult", "--after", "1", "And", "now?"];
        for arguments in [&question[..], &again] {
            let run = sandbox.ork(arguments);
            assert_eq!((run.code, run.stdout.as_str()), (Some(0), "ANSWER\n"));
            let call = call(&sandbox);
            calls.push(format!(
                "$ {program} {}\nwith {}\n{}\n",
                call.words,
                call.variables.join("\n     "),
                call.input.trim_end()
            ));
        }
    }
    assert_snapshot("consult.txt", &calls.join("\n"));
}

#[test]
fn whoever_asks_learns_who_answered() {
    let sandbox = answering();
    let run = sandbox.ork(&ASK);
    let notes = notes(&run);
    let root = fs::canonicalize(sandbox.path("")).unwrap();
    let introduction = format!(
        "run 1: codex m-1, on the account of {}, in {}",
        sandbox.user_home().join(".codex").display(),
        root.display()
    );
    assert_eq!(notes[0], introduction);
    assert!(notes[1].starts_with("answered after "), "{}", notes[1]);
    assert_eq!(notes[2], "to go on with it: ork consult --after 1 '...'");
    assert_eq!(notes.len(), 3);

    send(&sandbox, "codex", &prompt("codex", "s-0", "/"));
    let run = agent(&sandbox, "codex", "s-0", &[&ASK[..], &["--json"]].concat()).run();
    let report: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!(report["id"], 2);
    assert_eq!(report["caller"], name(&sandbox, "s-0"));
    assert_eq!(report["answer"], "ANSWER");
    assert_eq!(report["failure"], Value::Null);
    let answer = sandbox.ork_home().join("runs/2/answer.md");
    assert_eq!(fs::read_to_string(answer).unwrap(), "ANSWER");
}

#[test]
fn the_account_is_the_one_that_the_harness_uses() {
    let sandbox = answering();
    install(&sandbox, "claude", &print(WORKERS[0].2));
    let claude = [
        "consult", "--harness", "claude-code", "--model", "m-1", "Why?",
    ];
    let other = OsStr::new("/other");
    let asked = [
        (&claude, vec![("CLAUDE_CONFIG_DIR", other)], "/other"),
        (
            &claude,
            vec![("CLAUDE_CONFIG_DIR", other), ("ANTHROPIC_API_KEY", other)],
            "ANTHROPIC_API_KEY",
        ),
        (&ASK, vec![("CODEX_HOME", other)], "/other"),
        (&ASK, vec![("CODEX_API_KEY", other)], "CODEX_API_KEY"),
    ];
    for (arguments, variables, account) in asked {
        let run = sandbox.ork_with(arguments, &variables);
        let expected = format!("m-1, on the account of {account}, in ");
        assert!(notes(&run)[0].contains(&expected), "{}", run.stderr);
        for (name, _) in variables {
            assert!(call(&sandbox).variables.contains(&format!("{name}=/other")));
        }
    }

    // The conversation belongs to that account, wherever one goes on with it.
    for variables in [vec![], vec![("CLAUDE_CONFIG_DIR", OsStr::new("/third"))]] {
        let run = sandbox.ork_with(&["consult", "--after", "1", "And?"], &variables);
        assert!(notes(&run)[0].contains("account of /other, in "));
        let variables = call(&sandbox).variables;
        assert!(variables.contains(&"CLAUDE_CONFIG_DIR=/other".to_owned()));
    }
}

#[test]
fn a_question_can_come_with_something_to_read() {
    let sandbox = answering();
    let ask = [&ASK[..5], &["Is", "this", "right?", "-"]].concat();
    let run = sandbox.prepare(&ask).input("+ one line\n").run();
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let input = call(&sandbox).input;
    assert!(
        input.ends_with("\n\nIs this right?\n\n+ one line"),
        "{input}"
    );
}

#[test]
fn no_answer_is_a_failure_with_a_reason() {
    let refused = r#"{"type":"turn.failed","error":{"message":"no such model"}}"#;
    let silent = r#"{"type":"turn.completed"}"#;
    let broken = "echo first >&2\necho second >&2\nexit 3";
    for (then, reason) in [
        (print(refused), "no such model"),
        (print(silent), "it ended without a word"),
        (broken.to_owned(), "first\nsecond"),
    ] {
        let run = codex(&then).ork(&ASK);
        assert_eq!((run.code, run.stdout.as_str()), (Some(1), ""));
        let (_, outcome) = run.stderr.split_once('\n').unwrap();
        assert!(outcome.starts_with("error: no answer after "), "{outcome}");
        // There is no hint, because there is nothing to go on with.
        assert!(outcome.ends_with(&format!(": {reason}\n")), "{outcome}");
    }

    let sandbox = codex(&print(refused));
    let run = sandbox.ork(&[&ASK[..], &["--json"]].concat());
    let report: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!(run.code, Some(1));
    assert_eq!(report["failure"], "no such model");
    assert_eq!(report["answer"], Value::Null);
    let run = sandbox.ork(&["consult", "--after", "1", "And?"]);
    let missing = "error: run 1 ended before there was a conversation to go on with\n";
    assert_eq!((run.code, run.stderr.as_str()), (Some(1), missing));
}

/// It says something, and works until it is told to stop.
fn busy(sandbox: &Sandbox) -> String {
    let start = WORKERS[1]
        .2
        .trim_end_matches(r#"{"type":"turn.completed"}"#);
    let stopped = sandbox.path("stopped");
    format!(
        "trap 'echo > \"{}\"; exit 1' INT\n{}\nwhile :; do /bin/sleep 0.05; done",
        stopped.display(),
        print(start)
    )
}

#[test]
fn a_worker_stops_when_its_time_is_up() {
    let sandbox = Sandbox::new();
    install(&sandbox, "codex", &busy(&sandbox));
    let run = sandbox.ork(&[&ASK[..], &["--limit", "1s"]].concat());
    assert_eq!((run.code, run.stdout.as_str()), (Some(1), ""));
    let notes = notes(&run);
    assert!(notes[1].starts_with("error: no answer after "), "{notes:?}");
    assert!(notes[1].ends_with(": its time was up"), "{notes:?}");
    assert_eq!(notes[2], "to go on with it: ork consult --after 1 '...'");
    assert!(sandbox.path("stopped").exists());
}

#[test]
fn a_worker_does_not_outlive_whoever_waits_for_it() {
    let sandbox = Sandbox::new();
    install(&sandbox, "codex", &busy(&sandbox));
    let run = sandbox.prepare(&ASK).start();
    let record = sandbox.ork_home().join("runs/1/record.json");
    let has_begun = || fs::read_to_string(&record).is_ok_and(|it| it.contains("s-1"));
    wait_until("the conversation", has_begun);
    drop(run);
    wait_until("the end of the worker", || sandbox.path("stopped").exists());

    install(&sandbox, "codex", &print(WORKERS[1].2));
    let run = sandbox.ork(&["consult", "--after", "1", "And?"]);
    assert_eq!(run.stdout, "ANSWER\n", "{}", run.stderr);
}

#[test]
fn a_process_that_is_left_behind_holds_nothing_up() {
    let answer = print(WORKERS[1].2);
    let run = codex(&format!("/bin/sleep 20 &\n{answer}")).ork(&ASK);
    assert_eq!(run.stdout, "ANSWER\n", "{}", run.stderr);
}

#[test]
fn a_worker_hands_out_no_work() {
    let sandbox = answering();
    let run = sandbox.ork_with(&ASK, &[("ORK_RUN", OsStr::new("1"))]);
    let refusal =
        "error: you work for another agent already; tell it what you need from a third one\n";
    assert_eq!((run.code, run.stderr.as_str()), (Some(1), refusal));
}

#[test]
fn a_worker_is_no_session_of_its_own() {
    let sandbox = Sandbox::new();
    for (harness, _) in HARNESSES {
        let hook = |event: &Value| {
            let hook = sandbox.prepare(&["hook", harness]).env("ORK_RUN", "1");
            let run = hook.input(&event.to_string()).run();
            assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""));
            run.stdout
        };
        assert_eq!(hook(&prompt(harness, "s-1", "/")), "");
        assert_eq!(hook(&command(harness, "s-1", "ls")), "");
        let refusal = hook(&command(harness, "s-1", "yarn test"));
        assert!(refusal.contains("ork gate -- yarn test"), "{refusal}");
    }
    assert_eq!(sessions(&sandbox), Vec::<Value>::new());
}

#[test]
fn the_last_hundred_runs_are_kept() {
    let sandbox = answering();
    let run = |id: u32| sandbox.ork_home().join("runs").join(id.to_string());
    for id in 1..=100 {
        fs::create_dir_all(run(id)).unwrap();
    }
    // This one goes on, so it stays.
    let lock = File::create(run(1).join("lock")).unwrap();
    lock.lock().unwrap();
    for _ in 0..2 {
        assert_eq!(sandbox.ork(&ASK).code, Some(0));
    }
    assert!(run(1).exists() && !run(2).exists());
    assert!(run(3).exists() && run(102).join("answer.md").exists());
}

#[test]
fn a_request_that_cannot_work_is_refused() {
    let sandbox = answering();
    let model = ["--model", "m-1"];
    let usage = [
        (
            &["--harness", "kiro", model[0], model[1], "Why?"][..],
            "the harnesses are claude-code, codex, antigravity, opencode",
        ),
        (&["--harness", "codex", "Why?"], "--model <MODEL>"),
        (&["--harness", "codex", model[0], model[1]], "<TEXT>"),
        (
            &["--after", "1", model[0], model[1], "Why?"],
            "cannot be used with",
        ),
        (
            &[
                "--harness", "codex", model[0], model[1], "--limit", "5", "Why?",
            ],
            "write it like 90s, 45m or 2h",
        ),
    ];
    for (arguments, reason) in usage {
        let run = sandbox.ork(&[&["consult"], arguments].concat());
        assert_eq!(run.code, Some(2), "{arguments:?}");
        assert!(run.stderr.contains(reason), "{}", run.stderr);
    }

    let refusals = [
        (
            &["--harness", "opencode", model[0], model[1], "Why?"][..],
            "not on your PATH: opencode",
        ),
        (
            &["--harness", "codex", model[0], model[1], " "],
            "there is no text",
        ),
        (
            &["--after", "7", "Why?"],
            "there is no run 7, or not any more",
        ),
    ];
    for (arguments, reason) in refusals {
        let run = sandbox.ork(&[&["consult"], arguments].concat());
        let expected = format!("error: {reason}\n");
        assert_eq!(
            (run.code, run.stderr.as_str()),
            (Some(1), expected.as_str())
        );
    }
    let run = sandbox.ork(&[&ASK[..], &["--in", "nowhere"]].concat());
    assert!(
        run.stderr.starts_with("error: cannot work in "),
        "{}",
        run.stderr
    );
    assert!(!Path::new(&sandbox.ork_home()).join("runs").exists());
}

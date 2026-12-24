//! ork consult, with programs that answer as the real CLIs do.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::path::Path;

use serde_json::Value;

use crate::harness::{HARNESSES, agent, command, name, prompt, send, sessions};
use crate::support::{Run, Sandbox, assert_snapshot, wait_until};
use crate::worker::{WORKERS, answering, busy, call, codex, install, print, wait_for_words};

/// What someone does who asks Codex.
const ASK: [&str; 6] = ["consult", "--harness", "codex", "--model", "m-1", "Why?"];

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
            calls.push(call(&sandbox).show());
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
    assert!(notes[1].starts_with("run 1 ended after "), "{}", notes[1]);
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
        assert!(
            outcome.starts_with("error: run 1 failed after "),
            "{outcome}"
        );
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

#[test]
fn a_part_of_an_answer_does_not_pass_for_all_of_it() {
    let ask = |harness: &str, program: &str, output: &str| {
        let sandbox = Sandbox::new();
        install(&sandbox, program, &print(output));
        let run = sandbox.ork(&["consult", "--harness", harness, "--model", "m-1", "Why?"]);
        (sandbox, run)
    };

    // OpenCode goes on by itself. If something stops it there, there is no answer.
    let half = r#"{"type":"text","sessionID":"s-1","part":{"text":"The first half."}}
{"type":"step_finish","sessionID":"s-1","part":{"reason":"length"}}"#;
    let rest = r#"{"type":"text","sessionID":"s-1","part":{"text":"The second half."}}
{"type":"step_finish","sessionID":"s-1","part":{"reason":"stop"}}"#;
    let (_, run) = ask("opencode", "opencode", half);
    assert_eq!((run.code, run.stdout.as_str()), (Some(1), ""));
    let (_, run) = ask("opencode", "opencode", &[half, rest].join("\n"));
    let whole = "The first half.\n\nThe second half.\n";
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), whole));

    // Kiro does not, and calls it a success.
    let (sandbox, run) = ask(
        "kiro",
        "kiro-cli",
        r#"{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"The first half of the ans"}}}}
{"type":"runFinished","data":{"sessionId":"s-1","status":"success","stopReason":"max_tokens","finalText":"The first half of the ans","finalTextTruncated":false}}"#,
    );
    assert_eq!((run.code, run.stdout.as_str()), (Some(1), ""));
    let notes = notes(&run);
    let reason = ": its answer was cut off: max_tokens";
    assert!(notes[1].ends_with(reason), "{notes:?}");
    assert_eq!(notes[2], "to go on with it: ork consult --after 1 '...'");
    let log = sandbox.ork(&["run", "follow", "1"]).stdout;
    assert!(log.ends_with(" The first half of the ans\n"), "{log}");
}

#[test]
fn a_warning_of_claude_code_comes_with_its_answer() {
    let warning = "Warning: Unknown --effort value 'extreme'";
    for ((harness, program, output), is_shown) in [(WORKERS[0], true), (WORKERS[1], false)] {
        let sandbox = Sandbox::new();
        let warn = format!("echo \"{warning}\" >&2\n{}", print(output));
        install(&sandbox, program, &warn);
        let run = sandbox.ork(&[
            "consult", "--harness", harness, "--model", "m-1", "--effort", "extreme", "Why?",
        ]);
        assert_eq!((run.code, run.stdout.as_str()), (Some(0), "ANSWER\n"));
        assert_eq!(notes(&run).contains(&warning), is_shown, "{harness}");
    }
}

#[test]
fn a_worker_stops_when_its_time_is_up() {
    let sandbox = busy();
    // Long enough for its first words, also when much else goes on.
    let run = sandbox.ork(&[&ASK[..], &["--limit", "3s"]].concat());
    assert_eq!((run.code, run.stdout.as_str()), (Some(1), ""));
    let notes = notes(&run);
    assert!(
        notes[1].starts_with("error: run 1 failed after "),
        "{notes:?}"
    );
    assert!(notes[1].ends_with(": its time was up"), "{notes:?}");
    assert_eq!(notes[2], "to go on with it: ork consult --after 1 '...'");
    assert!(sandbox.path("stopped").exists());
}

#[test]
fn an_answer_counts_when_the_worker_stays_after_it() {
    let complaint = print(r#"{"type":"error","message":"interrupted"}"#);
    let answer = print(WORKERS[1].2);
    let sandbox = codex(&format!(
        "leave() {{\n{complaint}\nexit 1\n}}\ntrap leave INT\n{answer}\nwhile :; do /bin/sleep 0.05; \
         done"
    ));
    let run = sandbox.ork(&[&ASK[..], &["--limit", "3s"]].concat());
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), "ANSWER\n"));
    let notes = notes(&run);
    assert!(notes[1].starts_with("run 1 ended after "), "{notes:?}");
}

#[test]
fn a_worker_does_not_outlive_whoever_waits_for_it() {
    let sandbox = busy();
    let run = sandbox.prepare(&ASK).start();
    wait_for_words(&sandbox);
    drop(run);
    wait_until("the end of the worker", || sandbox.path("stopped").exists());

    let run = sandbox.ork(&["run", "follow", "1"]);
    let outcome =
        "error: run 1 was stopped from outside\nto go on with it: ork consult --after 1 '...'\n";
    assert_eq!((run.code, run.stderr.as_str()), (Some(1), outcome));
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
    let sandbox = busy();
    let refusal =
        "error: you work for another agent already; tell it what you need from a third one\n";
    let worker = [("ORK_RUN", OsStr::new("1"))];
    let run = sandbox.ork_with(&ASK, &worker);
    assert_eq!((run.code, run.stderr.as_str()), (Some(1), refusal));

    let active = sandbox
        .prepare(&["run", "--harness", "codex", "--model", "m-1", "Work."])
        .start();
    wait_for_words(&sandbox);
    let steer = sandbox.ork_with(&["run", "steer", "1", "Hijack."], &worker);
    assert_eq!((steer.code, steer.stderr.as_str()), (Some(1), refusal));
    assert!(!sandbox.ork_home().join("runs/1/addition.md").exists());
    drop(active);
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

        let focus = agent(&sandbox, harness, "s-1", &["focus", "x"]);
        let run = focus.env("ORK_RUN", "1").run();
        let reason = "error: only the agent of a session can do this, and this command does not \
                      come from one\n";
        assert_eq!((run.code, run.stderr.as_str()), (Some(1), reason));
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
            &["--harness", "other", model[0], model[1], "Why?"][..],
            "the harnesses are claude-code, codex, antigravity, opencode, kiro",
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
            "not on your PATH: opencode\nIf that is not so outside of a sandbox, run this command there.",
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
    fs::write(sandbox.path("file"), "").unwrap();
    let root = fs::canonicalize(sandbox.path("")).unwrap();
    for (directory, reason) in [
        ("nowhere", "No such file or directory (os error 2)"),
        ("file", "not a directory"),
    ] {
        let run = sandbox.ork(&[&ASK[..], &["--in", directory]].concat());
        let place = root.join(directory);
        let refusal = format!("error: cannot work in {}: {reason}\n", place.display());
        assert_eq!((run.code, run.stderr), (Some(1), refusal));
    }
    assert!(!Path::new(&sandbox.ork_home()).join("runs").exists());
}

#[test]
fn web_lookup_is_switched_on_only_with_the_flag_and_antigravity_notes_its_search() {
    let mut calls = Vec::new();
    for (harness, program, output) in WORKERS {
        let sandbox = Sandbox::new();
        install(&sandbox, program, &print(output));
        let first = [
            "consult", "--web", "--harness", harness, "--model", "m-1", "Look", "it", "up.",
        ];
        let again = ["consult", "--after", "1", "And", "now?"];
        for (with_web, arguments) in [(true, &first[..]), (false, &again)] {
            let run = sandbox.ork(arguments);
            assert_eq!((run.code, run.stdout.as_str()), (Some(0), "ANSWER\n"));
            if harness == "antigravity" {
                assert_eq!(
                    run.stderr.contains("this model may search"),
                    !with_web,
                    "{}",
                    run.stderr
                );
            }
            calls.push(call(&sandbox).show());
        }
    }
    assert_snapshot("consult_web.txt", &calls.join("\n"));

    // Conversely, --web on a follow-up enables web lookup after a first question without it.
    let sandbox = answering();
    assert_eq!(sandbox.ork(&ASK).code, Some(0));
    assert!(call(&sandbox).words.contains("web_search=\"disabled\""));
    let follow_web = sandbox.ork(&["consult", "--web", "--after", "1", "Look", "it", "up."]);
    assert_eq!(
        (follow_web.code, follow_web.stdout.as_str()),
        (Some(0), "ANSWER\n")
    );
    assert!(call(&sandbox).words.contains("web_search=\"live\""));

    // Without --web, Antigravity says in one line that its model may search.
    let sandbox = Sandbox::new();
    install(&sandbox, "agy", &print(WORKERS[2].2));
    let without_web = sandbox.ork(&[
        "consult", "--harness", "antigravity", "--model", "m-1", "Why?",
    ]);
    assert_eq!(
        (without_web.code, without_web.stdout.as_str()),
        (Some(0), "ANSWER\n")
    );
    let search_notes: Vec<_> = without_web
        .stderr
        .lines()
        .filter(|line| line.contains("this model may search"))
        .collect();
    assert_eq!(search_notes.len(), 1, "{}", without_web.stderr);

    // ork run has no --web option: user settings decide there.
    let run_web = sandbox.ork(&[
        "run", "--web", "--harness", "antigravity", "--model", "m-1", "Go.",
    ]);
    assert_eq!(run_web.code, Some(2));
}

#[test]
fn opencode_takes_only_open_weight_models_and_names_the_native_cli_for_others() {
    let sandbox = Sandbox::new();
    install(&sandbox, "opencode", &print(WORKERS[3].2));

    for (model, cli, harness) in [
        (
            "openrouter/anthropic/claude-sonnet-4",
            "claude",
            "claude-code",
        ),
        (
            "openrouter/~anthropic/claude-fable-5",
            "claude",
            "claude-code",
        ),
        ("opencode/claude-opus-4-6", "claude", "claude-code"),
        ("openrouter/openai/gpt-6-sol", "codex", "codex"),
        ("openrouter/~openai/o3-pro", "codex", "codex"),
        ("openrouter/google/gemini-3-pro", "agy", "antigravity"),
        ("~google/gemini-flash-latest", "agy", "antigravity"),
    ] {
        for command in ["consult", "run"] {
            let refused = sandbox.ork(&[command, "--harness", "opencode", "--model", model, "Go."]);
            assert_eq!(refused.code, Some(1), "{command} {model}");
            assert!(refused.stderr.contains(cli), "{}", refused.stderr);
            assert!(refused.stderr.contains(harness), "{}", refused.stderr);
        }
    }

    for open_model in [
        "openrouter/openai/gpt-oss-120b",
        "openrouter/~openai/gpt-oss-20b:free",
        "gpt-oss-120b",
        "openrouter/google/gemma-3-27b-it",
        "openrouter/~google/gemma-2-9b-it",
        "gemma-3-12b",
        "openrouter/deepseek/deepseek-v4",
    ] {
        let allowed = sandbox.ork(&[
            "consult", "--harness", "opencode", "--model", open_model, "Why?",
        ]);
        assert_eq!(
            (allowed.code, allowed.stdout.as_str()),
            (Some(0), "ANSWER\n"),
            "{open_model}"
        );
    }
}

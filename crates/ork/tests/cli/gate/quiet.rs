//! Simulated harnesses and child processes share one private ork home.

use std::fs;

use serde_json::{Value, json};

use super::{HOLD, gated, queue_second};
use crate::harness::{agent, command, name, prompt, send, stop};
use crate::support::{Sandbox, wait_until};

fn report(sandbox: &Sandbox, flag: &str) -> Value {
    let run = sandbox.ork(&["gate", flag, "--json"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    serde_json::from_str(&run.stdout).expect("valid report")
}

fn status(sandbox: &Sandbox) -> Value {
    let run = sandbox.ork(&["status", "--json"]);
    serde_json::from_str(&run.stdout).expect("valid status")
}

#[test]
fn a_reboot_tracks_the_original_session_after_it_stops() {
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", "one", "/repo"));
    let who = name(&sandbox, "one");
    let start = report(&sandbox, "--pause");
    assert_eq!(start["pending"], json!([who]));
    assert_eq!(start["ready"], false);
    assert_eq!(status(&sandbox)["gate"]["quiet"]["mode"], "paused");
    let cli = |args: &[&str]| agent(&sandbox, "codex", "one", args).run();
    assert_ne!(cli(&["gate", "--resume"]).code, Some(0));
    let saved = cli(&["gate", "--checkpoint", "Test the parser"]);
    assert_eq!(saved.code, Some(0), "{}", saved.stderr);
    let again = report(&sandbox, "--pause");
    assert_eq!(again["pending"], json!([]));
    assert_eq!(again["ready"], false);
    assert!(!status(&sandbox).to_string().contains("Test the parser"));
    send(&sandbox, "codex", &stop("codex", "one"));
    assert_eq!(report(&sandbox, "--handoff")["ready"], true);
    assert_eq!(report(&sandbox, "--resume")["paused"], false);
    let last = report(&sandbox, "--handoff");
    assert_eq!(last["sessions"][0]["next"], "Test the parser");
    assert_eq!(last["sessions"][0]["worktree"], "/repo");
    assert_eq!(
        report(&sandbox, "--pause")["sessions"][0]["next"],
        Value::Null
    );
}

#[test]
fn checkpoints_are_per_session_and_unconfirmed_work_does_not_vanish() {
    let sandbox = Sandbox::new();
    let args = ["gate", "--checkpoint", "Check the diff"];
    for id in ["p", "q"] {
        send(&sandbox, "claude-code", &prompt("claude-code", id, "/"));
    }
    assert_ne!(
        agent(&sandbox, "claude-code", "p", &args).run().code,
        Some(0)
    );
    report(&sandbox, "--pause");
    assert_ne!(sandbox.ork(&args).code, Some(0));
    assert_eq!(
        agent(&sandbox, "claude-code", "p", &args).run().code,
        Some(0)
    );
    let other = name(&sandbox, "q");
    for id in ["p", "q"] {
        send(&sandbox, "claude-code", &stop("claude-code", id));
    }
    let handoff = report(&sandbox, "--handoff");
    assert_eq!(handoff["pending"], json!([other]));
    assert_eq!(handoff["ready"], false);
}

#[test]
fn hooks_request_a_note_without_blocking_the_checkpoint_itself() {
    let sandbox = Sandbox::new();
    report(&sandbox, "--pause");
    let harness = "claude-code";
    let notice = send(&sandbox, harness, &prompt(harness, "p", "/")).unwrap();
    assert!(notice.contains("gate --checkpoint"));
    let before = |line: &str| {
        let event = command(harness, "p", line);
        sandbox
            .prepare(&["hook", harness])
            .input(&event.to_string())
            .run()
            .stdout
    };
    assert!(before("make test").contains("deny"));
    assert_eq!(before("ork gate --checkpoint 'Done. Review docs'"), "");
    assert!(before("ork gate --checkpoint 'step' && make test").contains("deny"));
    assert!(!before("ork status").contains("deny"));
    let run = sandbox.ork(&["run", "--harness", "codex", "--model", "test", "task"]);
    assert_eq!(run.code, Some(75), "{}", run.stderr);
    assert_eq!(report(&sandbox, "--handoff")["ready"], false);
    send(&sandbox, harness, &stop(harness, "p"));
    assert_eq!(
        report(&sandbox, "--handoff")["pending"],
        json!([name(&sandbox, "p")])
    );
}

#[test]
fn mail_waits_unread_and_does_not_restart_an_idle_session() {
    let sandbox = Sandbox::new();
    let harness = "claude-code";
    let start = prompt(harness, "one", "/");
    send(&sandbox, harness, &start);
    send(&sandbox, harness, &stop(harness, "one"));
    let recipient = name(&sandbox, "one");
    assert_eq!(report(&sandbox, "--pause")["ready"], true);
    let mail = sandbox.ork(&["mail", "send", &recipient, "Review the parser"]);
    assert_eq!(mail.code, Some(0), "{}", mail.stderr);
    assert!(mail.stdout.contains("quiet time"), "{}", mail.stdout);
    assert_eq!(send(&sandbox, harness, &stop(harness, "one")), None);
    report(&sandbox, "--resume");
    let notice = send(&sandbox, harness, &start).unwrap();
    assert!(notice.contains("Review the parser"));
    assert_eq!(send(&sandbox, harness, &start), None);
}

#[test]
fn a_filtered_benchmark_still_needs_the_gate() {
    let sandbox = Sandbox::new();
    for line in ["cargo bench --bench sort", "vitest bench src/sort.bench.ts"] {
        let hook = |command_line: &str| {
            let input = command("claude-code", "p", command_line);
            sandbox
                .prepare(&["hook", "claude-code"])
                .input(&input.to_string())
                .run()
                .stdout
        };
        assert!(hook(line).contains("deny"), "{line}");
        assert_eq!(hook(&format!("ork gate -- {line}")), "");
    }
}

#[test]
fn pause_drains_the_holder_and_defers_old_and_new_waiters_without_recording_failures() {
    let sandbox = Sandbox::new();
    let first = gated(&sandbox, HOLD).start();
    wait_until("the gate holder", || sandbox.path("started").exists());
    let waiting = queue_second(&sandbox);
    assert_eq!(report(&sandbox, "--pause")["gate_busy"], true);
    assert_eq!(waiting.finish().code, Some(75));
    let deferred = sandbox.ork(&["gate", "--urgent", "--", "cargo", "bench"]);
    assert_eq!(deferred.code, Some(75));
    assert!(deferred.stderr.contains("deferred"));
    assert!(!sandbox.path("second").exists());
    assert!(status(&sandbox)["gate"]["recent"].is_null());
    fs::write(sandbox.path("release"), "").unwrap();
    assert_eq!(first.finish().code, Some(0));
    assert_eq!(report(&sandbox, "--handoff")["ready"], true);
    report(&sandbox, "--resume");
    assert_eq!(gated(&sandbox, "echo done").run().stdout, "done\n");
}

#[test]
fn an_existing_turn_can_drain_nested_checks_while_new_work_is_held() {
    let sandbox = Sandbox::new();
    let ork = env!("CARGO_BIN_EXE_ork");
    fs::write(sandbox.path("check-2.sh"), "echo inner").unwrap();
    let script = format!("{HOLD}; exec \"{ork}\" gate -- /bin/sh check-2.sh");
    let first = gated(&sandbox, &script).start();
    wait_until("the gate holder", || sandbox.path("started").exists());
    report(&sandbox, "--pause");
    fs::write(sandbox.path("release"), "").unwrap();
    assert_eq!(first.finish().stdout, "inner\n");
    assert_eq!(report(&sandbox, "--handoff")["ready"], true);
}

#[test]
fn urgent_takes_priority_and_a_cancelled_request_releases_the_machine() {
    let sandbox = Sandbox::new();
    let first = gated(&sandbox, HOLD).start();
    wait_until("the gate holder", || sandbox.path("started").exists());
    let waiting = queue_second(&sandbox);
    let priority = sandbox
        .prepare(&["gate", "--urgent", "--", "cargo", "bench"])
        .start();
    wait_until("priority", || {
        status(&sandbox)["gate"]["quiet"]["mode"] == "urgent"
    });
    assert_eq!(waiting.finish().code, Some(75));
    assert_eq!(sandbox.ork(&["gate", "--", "cargo", "test"]).code, Some(75));
    assert_eq!(
        sandbox
            .ork(&["gate", "--urgent", "--", "cargo", "bench"])
            .code,
        Some(75)
    );
    drop(priority);
    wait_until("priority released", || {
        status(&sandbox)["gate"]["quiet"].is_null()
    });
    fs::write(sandbox.path("release"), "").unwrap();
    assert_eq!(first.finish().code, Some(0));
    assert_eq!(gated(&sandbox, "echo free").run().stdout, "free\n");
}

#[test]
fn benchmarks_never_run_ungated_or_turn_the_gate_into_a_general_shell() {
    let sandbox = Sandbox::new();
    let file = sandbox.path("file");
    fs::write(&file, "").unwrap();
    sandbox.script("bin/cargo", "echo ran");
    sandbox.script("bin/vitest", "echo ran");
    for args in [
        vec!["gate", "--", "cargo", "bench"],
        vec!["gate", "--exclusive", "--", "vitest", "bench"],
        vec!["gate", "--benchmark", "--", "cargo", "test"],
    ] {
        let run = sandbox.prepare(&args).env("ORK_HOME", &file).run();
        assert_eq!(run.code, Some(75), "{}", run.stderr);
        assert_eq!(run.stdout, "");
    }
    for args in [
        vec!["gate", "--urgent", "--", "/bin/sh", "-c", "echo ran"],
        vec!["gate", "--pause", "--resume"],
        vec!["gate", "--handoff", "--", "cargo", "test"],
        vec!["gate", "--benchmark"],
    ] {
        assert_ne!(sandbox.ork(&args).code, Some(0));
    }
    assert_eq!(
        sandbox
            .ork(&["gate", "--exclusive", "--", "cargo", "test"])
            .stdout,
        "ran\n"
    );
}

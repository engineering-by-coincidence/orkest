//! Mail sent from outside of any session, and addressing recipients by harness id.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

use serde_json::{Value, json};

use super::{FROM, TO, two};
use crate::harness::{HARNESSES, agent, command, event, name, prompt, send, stop};
use crate::support::Sandbox;

const TO_ID: &str = "Session-42-MixedCase";

#[test]
fn the_user_sends_a_message_from_outside_any_session() {
    for (harness, _) in HARNESSES {
        let sandbox = Sandbox::new();
        send(&sandbox, harness, &prompt(harness, TO_ID, "/"));
        let to = name(&sandbox, TO_ID);

        let sent = sandbox.ork(&["mail", "send", "--to", &to, "Please stop after the tests."]);
        assert_eq!((sent.code, sent.stderr.as_str()), (Some(0), ""));
        assert!(
            sent.stdout.starts_with(&format!("{to} is working")),
            "{}",
            sent.stdout
        );

        let step = if harness == "antigravity" {
            prompt(harness, TO_ID, "/")
        } else {
            command(harness, TO_ID, "ls")
        };
        let delivered = send(&sandbox, harness, &step).unwrap();
        for expected in [
            "outside of any session",
            "probably from your user",
            "approves nothing that needs your user's approval",
            "cannot be answered with",
            "in your own conversation, where your user reads",
            "user (outside of any session) wrote ",
            "\n> Please stop after the tests.\n",
        ] {
            assert!(
                delivered.contains(expected),
                "{harness} missing {expected:?} in:\n{delivered}"
            );
        }
        assert!(
            !delivered.contains("To answer, use"),
            "{harness} must not tell the agent to reply via ork mail:\n{delivered}"
        );
    }
}

#[test]
fn user_mail_has_no_session_sender_in_json_and_cannot_be_answered_with_mail() {
    let sandbox = Sandbox::new();
    send(&sandbox, "claude-code", &prompt("claude-code", TO_ID, "/"));
    let to = name(&sandbox, TO_ID);
    sandbox.ork(&["mail", "send", "--to", &to, "Please stop after the tests."]);

    let run = agent(&sandbox, "claude-code", TO_ID, &["mail", "read", "--json"]).run();
    let report: Value = serde_json::from_str(&run.stdout).unwrap();
    let messages = report["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["from"], "user");
    assert_eq!(messages[0]["harness"], Value::Null);
    assert_eq!(messages[0]["text"], "Please stop after the tests.");

    for bad in ["user", "USER", "ork"] {
        let reply = agent(
            &sandbox,
            "claude-code",
            TO_ID,
            &["mail", "send", "--to", bad, "ok"],
        )
        .run();
        assert_eq!(reply.code, Some(1), "{bad}");
        assert!(
            reply.stderr.contains("is no other open session"),
            "{}",
            reply.stderr
        );
    }
}

#[test]
fn a_worker_or_an_unreported_session_is_not_the_user() {
    let sandbox = Sandbox::new();
    send(&sandbox, "claude-code", &prompt("claude-code", TO, "/"));
    let to = name(&sandbox, TO);

    // A worker of `ork run` / `ork consult` has ORK_RUN and no session variable: refused as NoSession.
    let worker = sandbox
        .prepare(&["mail", "send", "--to", &to, "from worker"])
        .env("ORK_RUN", "1")
        .run();
    assert_eq!(worker.code, Some(1));
    assert!(
        worker
            .stderr
            .contains("only the agent of a session can do this"),
        "{}",
        worker.stderr
    );

    // When a harness session variable is present for a session not on file, it gets UnknownSession.
    for (_, variable) in HARNESSES {
        let unknown = sandbox
            .prepare(&["mail", "send", "--to", &to, "from unknown agent"])
            .env(variable, "unreported-id")
            .run();
        assert_eq!(unknown.code, Some(1), "{variable}");
        assert!(
            unknown
                .stderr
                .contains("the hooks have not reported this session"),
            "{variable}: {}",
            unknown.stderr
        );
    }

    // A session variable that is set to empty, whitespace, or invalid UTF-8 still marks an agent
    // environment and is refused as UnknownSession rather than sent as the user.
    let invalid_utf8 = OsStr::from_bytes(b"\xff\xfe");
    for variable in [
        "CLAUDE_CODE_SESSION_ID",
        "CODEX_SESSION_ID",
        "ANTIGRAVITY_ROOT_CONVERSATION_ID",
        "CLAUDECODE",
        "CODEX_THREAD_ID",
        "ANTIGRAVITY_CONVERSATION_ID",
    ] {
        for value in [OsStr::new(""), OsStr::new("   "), invalid_utf8] {
            let refused = sandbox
                .prepare(&["mail", "send", "--to", &to, "not the user"])
                .env(variable, value)
                .run();
            assert_eq!(refused.code, Some(1), "{variable}={value:?}");
            assert!(
                refused
                    .stderr
                    .contains("the hooks have not reported this session"),
                "{variable}={value:?}: {}",
                refused.stderr
            );
        }
    }
    assert_eq!(
        agent(&sandbox, "claude-code", TO, &["mail", "read"])
            .run()
            .stdout,
        "no mail\n"
    );
}

#[test]
fn everyone_can_address_a_recipient_by_its_harness_id_or_name() {
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", FROM, "/bin"));
    send(&sandbox, "claude-code", &prompt("claude-code", TO_ID, "/"));
    let to_name = name(&sandbox, TO_ID);

    // Outside any session: by harness id, both with `--to` and positionally.
    for args in [
        &["mail", "send", "--to", TO_ID, "from host by --to id"][..],
        &["mail", "send", TO_ID, "from host by id"],
    ] {
        let run = sandbox.ork(args);
        assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""), "{args:?}");
        assert!(
            run.stdout.starts_with(&format!("{to_name} ")),
            "{}",
            run.stdout
        );
    }

    // From an agent session: by harness id, both with `--to` and positionally.
    for args in [
        &["mail", "send", "--to", TO_ID, "from agent by --to id"][..],
        &["mail", "send", TO_ID, "from agent by id"],
    ] {
        let run = agent(&sandbox, "codex", FROM, args).run();
        assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""), "{args:?}");
    }

    // An agent cannot address itself by its own harness id either.
    let self_send = agent(
        &sandbox,
        "codex",
        FROM,
        &["mail", "send", "--to", FROM, "me"],
    )
    .run();
    assert_eq!(self_send.code, Some(1));
    assert!(
        self_send.stderr.contains("is no other open session"),
        "{}",
        self_send.stderr
    );

    let read = agent(&sandbox, "claude-code", TO_ID, &["mail", "read"]).run();
    assert_eq!(read.code, Some(0));
    for expected in [
        "from host by --to id",
        "from host by id",
        "from agent by --to id",
        "from agent by id",
        "outside of any session",
        "Mail from other agent sessions",
    ] {
        assert!(
            read.stdout.contains(expected),
            "missing {expected:?} in:\n{}",
            read.stdout
        );
    }
}

#[test]
fn only_direct_send_is_open_outside_a_session_and_limits_still_hold() {
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", TO, "/"));
    let to = name(&sandbox, TO);

    for forbidden in [
        &["mail", "read"][..],
        &["mail", "wait", "--for", "0"],
        &["mail", "ack", "1"],
        &["mail", "send", "project", "broadcast"],
        &["mail", "send", "--to", "project", "broadcast"],
        &["mail", "send", "--to", "PROJECT", "broadcast"],
    ] {
        let run = sandbox.ork(forbidden);
        assert_eq!(run.code, Some(1), "{forbidden:?}");
        assert!(
            run.stderr
                .contains("only the agent of a session can do this"),
            "{forbidden:?}: {}",
            run.stderr
        );
    }

    let empty = sandbox.ork(&["mail", "send", "--to", &to, "   "]);
    assert_eq!(empty.code, Some(1));
    assert!(empty.stderr.contains("it is empty"), "{}", empty.stderr);

    let long = "x".repeat(6001);
    let too_long = sandbox.ork(&["mail", "send", "--to", &to, &long]);
    assert_eq!(too_long.code, Some(1));
    assert!(too_long.stderr.contains("6000 fit"), "{}", too_long.stderr);
}

#[test]
fn json_answers_tell_a_host_application_whether_the_recipient_was_woken_busy_or_unreachable() {
    let sandbox = two("codex");
    let to = name(&sandbox, TO);

    // 1. Busy (`working`): will read at its next step.
    let busy = sandbox.ork(&["mail", "send", "--json", "--to", TO, "while busy"]);
    assert_eq!(busy.code, Some(0), "{}", busy.stderr);
    let report: Value = serde_json::from_str(&busy.stdout).unwrap();
    assert_eq!(report["sent"][0]["to"], to);
    assert_eq!(report["sent"][0]["harness"], "codex");
    assert_eq!(report["sent"][0]["outcome"], "working");

    // Take the first message so the mailbox is clean.
    assert!(send(&sandbox, "codex", &command("codex", TO, "ls")).is_some());

    // 2. Idle and unreachable (`later` when codex is missing, `waiting` when interrupted).
    send(&sandbox, "codex", &stop("codex", TO));
    let unreachable = sandbox.ork(&["mail", "send", "--json", "--to", TO, "no codex binary"]);
    let report: Value = serde_json::from_str(&unreachable.stdout).unwrap();
    assert_eq!(report["sent"][0]["outcome"], "later");
    assert!(
        report["sent"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("no `codex` on the PATH"),
        "{report}"
    );
    assert!(send(&sandbox, "codex", &prompt("codex", TO, "/")).is_some());

    send(&sandbox, "codex", &event("Interrupt", TO, Value::Null));
    let interrupted = sandbox.ork(&["mail", "send", "--json", "--to", TO, "after esc"]);
    let report: Value = serde_json::from_str(&interrupted.stdout).unwrap();
    assert_eq!(report["sent"][0]["outcome"], json!("waiting"), "{report}");
    assert_eq!(report["sent"][0]["reason"], "its user has interrupted it");
    assert!(send(&sandbox, "codex", &prompt("codex", TO, "/")).is_some());

    // 3. Idle and woken (`woken`): codex queue triggers the recipient's turn and reads the message.
    send(&sandbox, "codex", &stop("codex", TO));
    let ork = env!("CARGO_BIN_EXE_ork");
    let turn = prompt("codex", TO, "/");
    let wake_note = sandbox.path("wake-note");
    sandbox.script(
        "bin/codex",
        &format!(
            "printf '%s' \"$5\" > '{}'\necho '{turn}' | '{ork}' hook codex > /dev/null",
            wake_note.display()
        ),
    );
    let woken = sandbox.ork(&["mail", "send", "--json", "--to", TO, "wake up"]);
    let report: Value = serde_json::from_str(&woken.stdout).unwrap();
    assert_eq!(report["sent"][0]["outcome"], "woken", "{report}");
    let note = std::fs::read_to_string(&wake_note).unwrap();
    assert!(note.contains("outside of any session"), "{note}");
    assert!(note.contains("approves nothing"), "{note}");
}

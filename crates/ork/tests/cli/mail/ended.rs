//! Telling open senders when a recipient ends or is found gone without having read their direct mail.

use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

use serde_json::{Value, json};

use super::{FROM, TO, mail, two};
use crate::harness::{agent, agy_event, event, name, prompt, send, stop};
use crate::support::Sandbox;

#[test]
fn a_session_that_ends_with_unread_direct_mail_notifies_each_open_sender_once() {
    let sandbox = Sandbox::new();
    for id in [FROM, "second", "closed-sender"] {
        send(&sandbox, "codex", &prompt("codex", id, "/"));
    }
    send(&sandbox, "claude-code", &prompt("claude-code", TO, "/"));
    let to = name(&sandbox, TO);

    // `FROM` sends two direct messages; `second` sends one; `closed-sender` sends one and then ends.
    mail(&sandbox, &[&to, "Can you export the parser AST types?"]);
    mail(&sandbox, &[&to, "Also check line numbers on errors."]);
    agent(
        &sandbox,
        "codex",
        "second",
        &["mail", "send", &to, "Hold off on Cargo.toml."],
    )
    .run();
    agent(
        &sandbox,
        "codex",
        "closed-sender",
        &["mail", "send", &to, "I am leaving soon."],
    )
    .run();
    send(
        &sandbox,
        "codex",
        &event("SessionEnd", "closed-sender", Value::Null),
    );

    // Project mail and user mail to `TO` must NOT trigger unread notices.
    agent(&sandbox, "codex", FROM, &["mail", "send", "project", "FYI"]).run();
    sandbox.ork(&["mail", "send", "--to", &to, "User note"]);
    // Clear the project broadcast that `second` received from `FROM`.
    let _ = send(&sandbox, "codex", &prompt("codex", "second", "/"));

    // Now `TO` ends cleanly (not a `/clear`).
    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", TO, json!({ "reason": "other" })),
    );

    // `FROM` receives ONE combined message from `ork` covering both unread direct messages, not project/user mail.
    let from_mail = agent(&sandbox, "codex", FROM, &["mail", "read", "--json"]).run();
    let report: Value = serde_json::from_str(&from_mail.stdout).unwrap();
    let notices = report["messages"].as_array().unwrap();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0]["from"], "ork");
    assert_eq!(notices[0]["harness"], Value::Null);
    let body = notices[0]["text"].as_str().unwrap();
    for expected in [
        &format!("{to} (claude-code) ended at "),
        " UTC without reading 2 messages from you:",
        "\"Can you export the parser AST types?\"",
        "\"Also check line numbers on errors.\"",
    ] {
        assert!(body.contains(expected), "missing {expected:?} in:\n{body}");
    }
    assert!(!body.contains("FYI"), "{body}");
    assert!(!body.contains("User note"), "{body}");

    // `second` gets its own single-message notice; `closed-sender` gets nothing.
    let second_text = send(&sandbox, "codex", &prompt("codex", "second", "/")).unwrap();
    assert!(second_text.contains("ork wrote "), "{second_text}");
    assert!(
        second_text.contains("\"Hold off on Cargo.toml.\""),
        "{second_text}"
    );
    assert!(
        !second_text.contains("To answer, use"),
        "notices from ork cannot be answered:\n{second_text}"
    );

    let closed_box = sandbox
        .ork_home()
        .join("mail")
        .join(ork_sessions::key("codex", "closed-sender"));
    assert!(!closed_box.exists(), "closed sender got mail");

    // If `FROM` itself now ends without acknowledging `ork`'s notice, `ork` sends no notice for its own mail.
    send(&sandbox, "codex", &event("SessionEnd", FROM, Value::Null));
}

#[test]
fn clear_does_not_tell_the_sender_that_the_recipient_has_ended() {
    // Claude Code `/clear`.
    let sandbox = two("claude-code");
    let to = name(&sandbox, TO);
    mail(&sandbox, &[&to, "survives clear"]);
    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", TO, json!({ "reason": "clear" })),
    );
    sandbox.ork(&["status"]);
    send(
        &sandbox,
        "claude-code",
        &event("SessionStart", "after-clear", json!({ "source": "clear" })),
    );
    assert_eq!(
        agent(&sandbox, "codex", FROM, &["mail", "read"])
            .run()
            .stdout,
        "no mail\n"
    );

    // Codex `/clear` followed by late `SessionEnd` of the old session id.
    let codex = two("codex");
    let to = name(&codex, TO);
    send(&codex, "codex", &stop("codex", TO));
    mail(&codex, &[&to, "survives codex clear"]);
    send(
        &codex,
        "codex",
        &event(
            "SessionStart",
            "after-clear",
            json!({ "source": "clear", "cwd": "/" }),
        ),
    );
    send(&codex, "codex", &event("SessionEnd", TO, Value::Null));
    assert_eq!(
        agent(&codex, "codex", FROM, &["mail", "read"]).run().stdout,
        "no mail\n"
    );
}

#[test]
fn a_killed_session_is_reported_once_even_when_many_processes_look_at_once() {
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", FROM, "/bin"));

    // Start `TO` in a child shell that exits immediately, simulating `kill -9` (no SessionEnd).
    let ork = env!("CARGO_BIN_EXE_ork");
    let killed = sandbox.program("/bin/sh", &["-c", "\"$0\" hook claude-code; exit", ork]);
    let start_to = prompt("claude-code", TO, "/");
    // Keep `TO` alive just long enough? No: instead, let's lock an Antigravity lock file so `TO` is
    // open while `FROM` sends two messages, then drop the lock to simulate sudden death!
    drop(killed);
    drop(start_to);

    let locks = sandbox.user_home().join(".gemini/antigravity-cli/presence");
    fs::create_dir_all(&locks).unwrap();
    let lock = File::create(locks.join(format!("{TO}.lock"))).unwrap();
    lock.lock().unwrap();
    send(&sandbox, "antigravity", &agy_event("PreInvocation", TO, TO));
    let to = name(&sandbox, TO);
    mail(&sandbox, &[&to, "First unread request"]);
    mail(&sandbox, &[&to, "Second unread request"]);

    // `TO` dies suddenly without any hook event: its lock is released.
    drop(lock);

    // Eight concurrent `ork status` processes discover `TO` gone at the exact same moment.
    let lookers: Vec<_> = (0..8)
        .map(|_| sandbox.prepare(&["status"]).start())
        .collect();
    for looker in lookers {
        assert_eq!(looker.finish().code, Some(0));
    }

    // `FROM` receives exactly ONE combined notice, and looking again produces no second notice.
    let read_from = || {
        let run = agent(&sandbox, "codex", FROM, &["mail", "read", "--json"]).run();
        let report: Value = serde_json::from_str(&run.stdout).unwrap();
        report["messages"].as_array().unwrap().clone()
    };
    let notices = read_from();
    assert_eq!(notices.len(), 1, "{notices:?}");
    let body = notices[0]["text"].as_str().unwrap();
    assert!(
        body.contains(&format!("{to} (antigravity) ended ")),
        "{body}"
    );
    assert!(body.contains("\"First unread request\""), "{body}");
    assert!(body.contains("\"Second unread request\""), "{body}");

    // Acknowledge it, then look again and start a new session that prunes `TO`: still no second notice.
    let id = notices[0]["id"].as_str().unwrap();
    agent(&sandbox, "codex", FROM, &["mail", "ack", id]).run();
    sandbox.ork(&["status"]);
    send(&sandbox, "codex", &prompt("codex", "pruner", "/"));
    assert_eq!(read_from(), [] as [Value; 0]);
    // Meanwhile `TO`'s own unread messages remain in `TO`'s mailbox if it is later resumed.
    let resumed_lock = File::create(locks.join(format!("{TO}.lock"))).unwrap();
    resumed_lock.lock().unwrap();
    let resumed = send(&sandbox, "antigravity", &agy_event("PreInvocation", TO, TO)).unwrap();
    assert!(resumed.contains("> First unread request\n"), "{resumed}");
    assert!(resumed.contains("> Second unread request\n"), "{resumed}");
}

#[test]
fn the_notice_wakes_an_idle_sender_and_ends_a_waiting_one() {
    // 1. Wakes an idle sender when the recipient ends.
    let sandbox = two("claude-code");
    let to = name(&sandbox, TO);
    mail(&sandbox, &[&to, "Please review crates/ork-mail"]);
    send(&sandbox, "codex", &stop("codex", FROM));

    let woken = sandbox.path("woken-from");
    let ork = env!("CARGO_BIN_EXE_ork");
    let turn = prompt("codex", FROM, "/bin");
    let stand_in = sandbox.script(
        "bin/codex",
        &format!(
            "[ -n \"$3\" ] || exit 0\necho '{turn}' | '{ork}' hook codex > '{}'",
            woken.display()
        ),
    );
    let _ = Command::new(&stand_in).status().unwrap();
    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", TO, Value::Null),
    );
    let delivered = fs::read_to_string(&woken).unwrap();
    assert!(
        delivered.contains("Please review crates/ork-mail"),
        "{delivered}"
    );

    // 2. Ends `ork mail wait` when a killed recipient's lock drops while no other command runs.
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", FROM, "/bin"));
    let locks = sandbox.user_home().join(".gemini/antigravity-cli/presence");
    fs::create_dir_all(&locks).unwrap();
    let lock = File::create(locks.join(format!("{TO}.lock"))).unwrap();
    lock.lock().unwrap();
    send(&sandbox, "antigravity", &agy_event("PreInvocation", TO, TO));
    mail(&sandbox, &[&name(&sandbox, TO), "Waiting on your answer"]);

    let waiting = agent(&sandbox, "codex", FROM, &["mail", "wait", "--for", "9"]).start();
    sleep(Duration::from_millis(80));
    drop(lock);
    let finished = waiting.finish();
    assert_eq!(finished.code, Some(0), "{}", finished.stderr);
    assert!(
        finished.stdout.contains("\"Waiting on your answer\""),
        "{}",
        finished.stdout
    );
}

#[test]
fn wide_unread_messages_fit_the_notice_limit_and_failed_stores_retry_without_duplicates() {
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", FROM, "/bin"));
    let locks = sandbox.user_home().join(".gemini/antigravity-cli/presence");
    fs::create_dir_all(&locks).unwrap();
    let lock = File::create(locks.join(format!("{TO}.lock"))).unwrap();
    lock.lock().unwrap();
    send(&sandbox, "antigravity", &agy_event("PreInvocation", TO, TO));
    let to = name(&sandbox, TO);

    // Twenty-two messages with 100 four-byte wide characters each (~8,800 bytes together > 6,000).
    let wide = "🦀".repeat(100);
    for index in 0..22 {
        mail(&sandbox, &[&to, &format!("{wide} {index}")]);
    }
    drop(lock);

    // While FROM's mailbox cannot be written, the notice cannot be stored and is not claimed for good.
    let from_box = sandbox
        .ork_home()
        .join("mail")
        .join(ork_sessions::key("codex", FROM));
    fs::create_dir_all(&from_box).unwrap();
    fs::set_permissions(&from_box, fs::Permissions::from_mode(0o500)).unwrap();
    assert_eq!(sandbox.ork(&["status"]).code, Some(0));
    fs::set_permissions(&from_box, fs::Permissions::from_mode(0o700)).unwrap();

    // Once writable, six concurrent `ork status` calls store one bounded notice that fits.
    let lookers: Vec<_> = (0..6)
        .map(|_| sandbox.prepare(&["status"]).start())
        .collect();
    for looker in lookers {
        assert_eq!(looker.finish().code, Some(0));
    }

    let run = agent(&sandbox, "codex", FROM, &["mail", "read", "--json"]).run();
    let report: Value = serde_json::from_str(&run.stdout).unwrap();
    let notices = report["messages"].as_array().unwrap();
    assert_eq!(notices.len(), 1, "{notices:?}");
    let body = notices[0]["text"].as_str().unwrap();
    assert!(
        ork_mail::wire_size(body) <= ork_mail::LONGEST,
        "{}",
        body.len()
    );
    assert!(
        body.contains("without reading 22 messages from you:"),
        "{body}"
    );
    assert!(body.contains("🦀"), "{body}");
    assert!(body.contains("\n- and "), "{body}");
}

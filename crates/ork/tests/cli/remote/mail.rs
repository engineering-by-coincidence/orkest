//! Sending mail across machines over SSH, receiving it, and answering back.

use std::os::unix::fs::symlink;

use serde_json::{Value, json};

use super::{HOST, Pair, install_ssh, this_machine, write_policy};
use crate::harness::{agent, command, name, prompt, send, stop};
use crate::support::Conversation;

fn remote_session(pair: &Pair, harness: &str, id: &str) -> String {
    let event = prompt(harness, id, "/");
    let run = pair
        .there(&["hook", harness])
        .input(&event.to_string())
        .run();
    assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""));
    let status = pair.remote_ork(&["status", "--json"]);
    let report: Value = serde_json::from_str(&status.stdout).expect("status is JSON");
    report
        .get("sessions")
        .and_then(Value::as_array)
        .expect("sessions array")
        .iter()
        .find(|it| it.get("id").and_then(Value::as_str) == Some(id))
        .and_then(|it| it.get("name").and_then(Value::as_str))
        .expect("session listed")
        .to_owned()
}

fn remote_hook(pair: &Pair, harness: &str, event: &Value) -> Option<String> {
    let run = pair
        .there(&["hook", harness])
        .input(&event.to_string())
        .run();
    assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""));
    if run.stdout.is_empty() {
        return None;
    }
    let answer: Value = serde_json::from_str(&run.stdout).expect("hook answer is JSON");
    let pointer = match harness {
        "antigravity" => "/injectSteps/0/systemMessage/systemMessage",
        _ => "/hookSpecificOutput/additionalContext",
    };
    answer
        .pointer(pointer)
        .and_then(Value::as_str)
        .map(str::to_owned)
}

#[test]
fn session_mail_reaches_remote_teammates_with_receipts_and_reply_command() {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);
    let machine = this_machine();

    send(
        &pair.sandbox,
        "codex",
        &prompt("codex", "local-sender", "/"),
    );
    let sender = name(&pair.sandbox, "local-sender");
    let remote_cc = remote_session(&pair, "claude-code", "rem-cc");
    let remote_agy = remote_session(&pair, "antigravity", "rem-agy");

    let addr_cc = format!("{remote_cc}@{HOST}");
    let sent_text = agent(
        &pair.sandbox,
        "codex",
        "local-sender",
        &["mail", "send", &addr_cc, "Can you check the Linux build?"],
    )
    .run();
    assert_eq!((sent_text.code, sent_text.stderr.as_str()), (Some(0), ""));
    assert!(
        sent_text
            .stdout
            .starts_with(&format!("{addr_cc} is working, and reads this "))
    );

    let addr_agy = format!("{remote_agy}@{HOST}");
    let sent_json = agent(
        &pair.sandbox,
        "codex",
        "local-sender",
        &[
            "--on", HOST, "mail", "send", "--json", &remote_agy, "Check macOS too.",
        ],
    )
    .run();
    assert_eq!((sent_json.code, sent_json.stderr.as_str()), (Some(0), ""));
    let report: Value = serde_json::from_str(&sent_json.stdout).unwrap();
    assert_eq!(report["sent"][0]["to"], addr_agy);
    assert_eq!(report["sent"][0]["harness"], "antigravity");
    assert_eq!(report["sent"][0]["outcome"], "working");

    let expected_from = format!("{sender}@{machine}");
    let expected_reply = format!(
        "To answer, run `ork mail send {expected_from} '...'`, outside of a sandbox if you have one."
    );
    let cc_read = remote_hook(
        &pair,
        "claude-code",
        &command("claude-code", "rem-cc", "ls"),
    )
    .unwrap();
    let agy_read =
        remote_hook(&pair, "antigravity", &prompt("antigravity", "rem-agy", "/")).unwrap();
    for delivered in [&cc_read, &agy_read] {
        assert!(delivered.contains("They are teammates"), "{delivered}");
        assert!(
            !delivered.contains("probably from your user"),
            "{delivered}"
        );
        assert!(delivered.contains(&format!("\n{expected_from} wrote ")));
        assert!(delivered.contains(&expected_reply), "{delivered}");
    }
    assert!(cc_read.contains("\n> Can you check the Linux build?\n"));
    assert!(agy_read.contains("\n> Check macOS too.\n"));
}

#[test]
fn quiet_mail_user_mail_and_bidirectional_answers_work() {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);
    let machine = this_machine();

    send(
        &pair.sandbox,
        "codex",
        &prompt("codex", "local-sender", "/"),
    );
    let expected_from = format!("{}@{machine}", name(&pair.sandbox, "local-sender"));
    let remote_cc = remote_session(&pair, "claude-code", "rem-cc");
    let addr_cc = format!("{remote_cc}@{HOST}");

    remote_hook(&pair, "claude-code", &stop("claude-code", "rem-cc"));
    let quiet = agent(
        &pair.sandbox,
        "codex",
        "local-sender",
        &["mail", "send", "--quiet", &addr_cc, "For later."],
    )
    .run();
    assert_eq!(quiet.code, Some(0), "{}", quiet.stderr);
    assert!(quiet.stdout.starts_with(&format!(
        "{addr_cc} reads this with its next prompt at the latest: quiet"
    )));
    let quiet_read =
        remote_hook(&pair, "claude-code", &prompt("claude-code", "rem-cc", "/")).unwrap();
    assert!(quiet_read.contains("\n> For later.\n"));

    pair.clear_ssh_trace();
    let from_user = pair
        .sandbox
        .ork(&["mail", "send", &addr_cc, "Pause after this commit."]);
    assert_eq!((from_user.code, from_user.stderr.as_str()), (Some(0), ""));
    assert!(!pair.ssh_args().pop().unwrap().contains("--asked-by"));
    let user_read = remote_hook(
        &pair,
        "claude-code",
        &command("claude-code", "rem-cc", "ls"),
    )
    .unwrap();
    assert!(user_read.contains("probably from your user"));
    assert!(user_read.contains("user (outside of any session) wrote "));
    assert!(!user_read.contains("To answer"));

    let local_bin = pair.sandbox.user_home().join(".local/bin");
    std::fs::create_dir_all(&local_bin).unwrap();
    symlink(env!("CARGO_BIN_EXE_ork"), local_bin.join("ork")).unwrap();
    install_ssh(
        &pair.remote_home.join(".local/bin/ssh"),
        &pair.sandbox.user_home(),
        None,
        None,
    );
    write_policy(
        &pair.remote_home,
        &json!({ "hosts": { machine.as_str(): {} } }).to_string(),
    );
    let reply = pair
        .there(&["mail", "send", &expected_from, "Linux build is green."])
        .env("CLAUDE_CODE_SESSION_ID", "rem-cc")
        .run();
    assert_eq!((reply.code, reply.stderr.as_str()), (Some(0), ""));
    assert!(
        reply
            .stdout
            .starts_with(&format!("{expected_from} is working"))
    );
    let back = send(
        &pair.sandbox,
        "codex",
        &command("codex", "local-sender", "ls"),
    )
    .unwrap();
    assert!(back.contains("\n> Linux build is green.\n"));
    assert!(back.contains(&format!(
        "`ork mail send {remote_cc}@{machine} '...'`, outside of a sandbox"
    )));
}

#[test]
fn project_unknown_recipients_conflicting_hosts_and_mcp_mail_send_are_handled() {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);
    send(&pair.sandbox, "codex", &prompt("codex", "local-s", "/"));

    for args in [
        &["--on", HOST, "mail", "send", "project", "broadcast"][..],
        &["--on", HOST, "mail", "send", "--to", "PROJECT", "broadcast"],
        &["mail", "send", "project@builder", "broadcast"],
        &["mail", "send", "--to", "project@builder", "broadcast"],
    ] {
        let run = agent(&pair.sandbox, "codex", "local-s", args).run();
        assert_eq!(run.code, Some(1), "{args:?}");
        assert!(
            run.stderr
                .contains("a message to a project stays on this machine")
        );
    }
    let conflict = pair
        .sandbox
        .ork(&["--on", HOST, "mail", "send", "who@other", "hi"]);
    assert_eq!(conflict.code, Some(1));
    assert_eq!(conflict.stderr, "error: who@other is not on builder\n");
    assert!(!pair.ssh_was_called());

    let existing = remote_session(&pair, "claude-code", "rem-1");
    let nobody = agent(
        &pair.sandbox,
        "codex",
        "local-s",
        &["mail", "send", "nobody@builder", "hello"],
    )
    .run();
    assert_eq!(
        (nobody.code, nobody.stderr),
        (
            Some(1),
            format!(
                "error: {HOST}: `nobody` is no other open session; these are:\n  \
                 {existing} (claude-code)\n"
            )
        )
    );

    pair.clear_ssh_trace();
    let mut server: Conversation = pair.sandbox.prepare(&["mcp", "codex"]).converse();
    for (id, quiet, expected_cmd) in [
        (1, false, "`ork mail send someone@builder '...'`"),
        (2, true, "`ork mail send someone@builder '...'`"),
    ] {
        let req = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": "mail_send",
                "arguments": { "to": "someone@builder", "text": "hi", "quiet": quiet },
                "_meta": { "sessionId": "local-s" }
            }
        });
        server.say(req.to_string());
        let ans: Value = serde_json::from_str(&server.hear()).unwrap();
        assert_eq!(ans["result"]["isError"], true);
        let text = ans["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains(expected_cmd) && text.contains("outside of a sandbox"));
    }
    assert!(!pair.ssh_was_called());
}

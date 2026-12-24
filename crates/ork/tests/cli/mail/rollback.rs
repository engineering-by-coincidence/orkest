//! Partial mark handover and rollback of unread messages on unwritable or cancelled answers.

use std::fs;
use std::io::{self, Write};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

use serde_json::{Value, json};

use super::{FROM, TO, mail, two, unread};
use crate::harness::{agy_event, command, name, send};

#[test]
fn a_hook_hands_out_the_first_message_when_marking_the_second_fails() {
    let sandbox = two("claude-code");
    let to = name(&sandbox, TO);
    mail(&sandbox, &[&to, "first message"]);
    mail(&sandbox, &[&to, "second message"]);

    let box_dir = sandbox
        .ork_home()
        .join("mail")
        .join(ork_sessions::key("claude-code", TO));
    let second_id = unread(&sandbox, "claude-code")[1]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    fs::create_dir_all(box_dir.join("sub")).unwrap();
    let broken = json!({
        "id": "sub/broken",
        "from": name(&sandbox, FROM),
        "harness": "codex",
        "text": "broken second",
        "sent": 10,
        "is_quiet": false,
    })
    .to_string();
    fs::write(box_dir.join(format!("{second_id}.json")), &broken).unwrap();
    fs::write(box_dir.join("sub/broken.json"), &broken).unwrap();

    let first_out = send(&sandbox, "claude-code", &command("claude-code", TO, "ls")).unwrap();
    assert!(first_out.contains("> first message\n"), "{first_out}");
}

#[test]
fn a_hook_whose_answer_cannot_be_written_returns_its_messages_to_unread() {
    let sandbox = two("claude-code");
    mail(&sandbox, &[&name(&sandbox, TO), "must not vanish"]);
    let (reader, writer) = io::pipe().unwrap();
    drop(reader);
    let mut child = Command::new(env!("CARGO_BIN_EXE_ork"))
        .args(["hook", "claude-code"])
        .env_clear()
        .env("HOME", sandbox.user_home())
        .env("PATH", sandbox.path("bin"))
        .stdin(Stdio::piped())
        .stdout(Stdio::from(writer))
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(command("claude-code", TO, "ls").to_string().as_bytes())
        .unwrap();
    let _ = child.wait().unwrap();

    let recovered = send(&sandbox, "claude-code", &command("claude-code", TO, "ls")).unwrap();
    assert!(recovered.contains("> must not vanish\n"), "{recovered}");
}

#[test]
fn an_mcp_server_whose_answer_cannot_be_written_returns_its_messages_to_unread() {
    let sandbox = two("antigravity");
    mail(&sandbox, &[&name(&sandbox, TO), "survives mcp write error"]);
    let call = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "mail_read",
            "arguments": {},
            "_meta": { "antigravity.google/root_conversation_id": TO },
        },
    });
    let (reader, writer) = io::pipe().unwrap();
    drop(reader);
    let mut child = Command::new(env!("CARGO_BIN_EXE_ork"))
        .args(["mcp", "antigravity"])
        .env_clear()
        .env("HOME", sandbox.user_home())
        .env("PATH", sandbox.path("bin"))
        .stdin(Stdio::piped())
        .stdout(Stdio::from(writer))
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, "{call}").unwrap();
        sleep(Duration::from_millis(80));
    }
    let _ = child.wait().unwrap();
    let delivered = send(&sandbox, "antigravity", &agy_event("PreInvocation", TO, TO)).unwrap();
    assert!(
        delivered.contains("> survives mcp write error\n"),
        "{delivered}"
    );
}

#[test]
fn a_cancelled_mcp_request_returns_already_present_messages_to_unread() {
    let sandbox = two("antigravity");
    mail(
        &sandbox,
        &[&name(&sandbox, TO), "survives pre-present cancel"],
    );
    let cancel = json!({
        "jsonrpc": "2.0",
        "method": "notifications/cancelled",
        "params": { "requestId": 7, "reason": "user hit esc" },
    });
    let call_7 = json!({
        "jsonrpc": "2.0",
        "id": 7,
        "method": "tools/call",
        "params": {
            "name": "mail_read",
            "arguments": {},
            "_meta": { "antigravity.google/root_conversation_id": TO },
        },
    });
    let ping = json!({ "jsonrpc": "2.0", "id": 8, "method": "ping" });
    let mut conv = sandbox.prepare(&["mcp", "antigravity"]).converse();
    conv.say(cancel.to_string());
    conv.say(call_7.to_string());
    conv.say(ping.to_string());
    let reply: Value = serde_json::from_str(&conv.hear()).unwrap();
    assert_eq!(reply["id"], 8);
    sleep(Duration::from_millis(50));
    let still_there = send(&sandbox, "antigravity", &agy_event("PreInvocation", TO, TO)).unwrap();
    assert!(
        still_there.contains("> survives pre-present cancel\n"),
        "{still_there}"
    );
}

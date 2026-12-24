//! Partial mark handover and rollback of unread messages on unwritable or cancelled answers.

use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::{FROM, TO, mail, two, unread};
use crate::harness::{agent, agy_event, command, event, name, prompt, send};
use crate::support::{Sandbox, wait_until};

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

fn mcp_tool_call(id: usize, tool: &str, arguments: &Value, conversation: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "tools/call",
        "params": {
            "name": tool,
            "arguments": arguments,
            "_meta": { "antigravity.google/root_conversation_id": conversation },
        },
    })
}

fn seed_pipe_fillers(sandbox: &Sandbox, count: usize) -> io::Result<Vec<PathBuf>> {
    let to_key = ork_sessions::key("antigravity", TO);
    let template = fs::read(
        sandbox
            .ork_home()
            .join("sessions")
            .join(format!("{to_key}.json")),
    )?;
    let base: Value = serde_json::from_slice(&template)?;
    let store = ork_mail::Mail::new(&sandbox.ork_home());
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::from_secs(1));
    let body = "x".repeat(5_600);
    let letter = ork_mail::Letter {
        from: "sender",
        harness: Some("codex"),
        text: &body,
        is_quiet: true,
        to_project: false,
    };
    let mut read_dirs = Vec::with_capacity(count);
    for index in 0..count {
        let id = format!("fill-{index}");
        let key = ork_sessions::key("antigravity", &id);
        let mut record = base.clone();
        if let Some(map) = record.as_object_mut() {
            map.insert("id".to_owned(), json!(id));
            map.insert("name".to_owned(), json!(format!("filler-{index}")));
        }
        fs::write(
            sandbox
                .ork_home()
                .join("sessions")
                .join(format!("{key}.json")),
            record.to_string(),
        )?;
        store
            .send(&key, letter, now)
            .map_err(|err| io::Error::other(err.to_string()))?;
        read_dirs.push(sandbox.ork_home().join("mail").join(&key).join("read"));
    }
    Ok(read_dirs)
}

#[test]
fn an_mcp_request_cancelled_while_its_answer_is_written_returns_its_messages_to_unread() {
    let sandbox = two("antigravity");
    let filler_reads = seed_pipe_fillers(&sandbox, 32).unwrap();
    mail(
        &sandbox,
        &[
            &name(&sandbox, TO),
            &format!("cancelled while writing {}", "x".repeat(5_400)),
        ],
    );

    let mut child = Command::new(env!("CARGO_BIN_EXE_ork"))
        .args(["mcp", "antigravity"])
        .env_clear()
        .env("HOME", sandbox.user_home())
        .env("PATH", sandbox.path("bin"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (mut stdin, mut stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());

    // Fill the 64 KB stdout pipe buffer and block `stdout().lock()` before sending `call 99`.
    for index in 0..32 {
        let filler = format!("fill-{index}");
        writeln!(
            stdin,
            "{}",
            mcp_tool_call(100 + index, "mail_read", &json!({}), &filler)
        )
        .unwrap();
    }
    stdin.flush().unwrap();
    wait_until("filler calls saturate stdout pipe", || {
        filler_reads
            .iter()
            .all(|dir| fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some()))
    });
    sleep(Duration::from_millis(30));

    writeln!(stdin, "{}", mcp_tool_call(99, "mail_read", &json!({}), TO)).unwrap();
    stdin.flush().unwrap();

    let to_key = ork_sessions::key("antigravity", TO);
    let read_dir = sandbox.ork_home().join("mail").join(&to_key).join("read");
    wait_until("mail marked read before answer finishes", || {
        fs::read_dir(&read_dir).is_ok_and(|mut entries| entries.next().is_some())
    });
    // Let worker 99 pass its pre-answer cancel check and block inside `answer` on `stdout().lock()`.
    sleep(Duration::from_millis(40));

    let cancel = json!({
        "jsonrpc": "2.0",
        "method": "notifications/cancelled",
        "params": { "requestId": 99, "reason": "cancelled mid-write" },
    });
    writeln!(stdin, "{cancel}").unwrap();
    writeln!(
        stdin,
        "{}",
        mcp_tool_call(200, "focus", &json!({ "text": "cancel-recorded" }), TO)
    )
    .unwrap();
    stdin.flush().unwrap();

    let focus_file = sandbox
        .ork_home()
        .join("sessions")
        .join(format!("{to_key}.focus"));
    wait_until(
        "stdin processed cancel while stdout was still blocked",
        || focus_file.exists(),
    );
    drop(stdin);
    io::copy(&mut stdout, &mut io::sink()).unwrap();
    let _ = child.wait().unwrap();

    let recovered = send(&sandbox, "antigravity", &agy_event("PreInvocation", TO, TO)).unwrap();
    assert!(
        recovered.contains("> cancelled while writing "),
        "{recovered}"
    );
}

#[test]
fn codex_clear_with_a_working_session_does_not_steal_an_earlier_ended_one() {
    // `earlier` ended first, and `failed` still looks `Working` after a failed model request when
    // `/clear` opens `failed-new` before `failed`'s delayed `SessionEnd` arrives.
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", "earlier", "/"));
    send(&sandbox, "codex", &prompt("codex", FROM, "/bin"));
    let earlier_name = name(&sandbox, "earlier");
    agent(
        &sandbox,
        "codex",
        FROM,
        &["mail", "send", &earlier_name, "for earlier alone"],
    )
    .run();
    send(
        &sandbox,
        "codex",
        &event("SessionEnd", "earlier", Value::Null),
    );

    send(&sandbox, "codex", &prompt("codex", "failed", "/"));
    let failed_name = name(&sandbox, "failed");
    send(
        &sandbox,
        "codex",
        &event(
            "SessionStart",
            "failed-new",
            json!({ "source": "clear", "cwd": "/" }),
        ),
    );
    let new_name = name(&sandbox, "failed-new");
    assert_ne!(new_name, earlier_name);
    assert_ne!(new_name, failed_name);
    let new_turn = send(&sandbox, "codex", &prompt("codex", "failed-new", "/")).unwrap();
    assert!(!new_turn.contains("for earlier alone"), "{new_turn}");
    let resumed_earlier = send(&sandbox, "codex", &prompt("codex", "earlier", "/")).unwrap();
    assert!(
        resumed_earlier.contains("> for earlier alone\n"),
        "{resumed_earlier}"
    );
}

#[test]
fn takeover_writes_next_marker_before_new_session_record_so_an_interrupted_clear_recovers() {
    let sandbox = two("claude-code");
    let old_name = name(&sandbox, TO);
    mail(&sandbox, &[&old_name, "survives interrupted clear"]);
    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", TO, json!({ "reason": "clear" })),
    );

    // Put a directory at `<new>.json` so `replace(&new_path, ...)` fails with `EISDIR` right after
    // `begin_take_over` writes `<old>.next`.
    let old_next = sandbox
        .ork_home()
        .join("sessions")
        .join(format!("{}.next", ork_sessions::key("claude-code", TO)));
    let new_record = sandbox.ork_home().join("sessions").join(format!(
        "{}.json",
        ork_sessions::key("claude-code", "after-crash")
    ));
    fs::create_dir_all(&new_record).unwrap();

    let failed = sandbox
        .prepare(&["hook", "claude-code"])
        .input(&event("SessionStart", "after-crash", json!({ "source": "clear" })).to_string())
        .run();
    assert_ne!(failed.code, Some(0));
    assert!(
        old_next.exists(),
        ".next marker must be written before the new session record"
    );

    // Remove the obstacle and send a normal prompt (not `source: clear`): the next hook finishes it.
    fs::remove_dir(&new_record).unwrap();
    let delivered = send(
        &sandbox,
        "claude-code",
        &prompt("claude-code", "after-crash", "/"),
    )
    .unwrap();
    assert!(
        delivered.contains("> survives interrupted clear\n"),
        "{delivered}"
    );
    assert_eq!(name(&sandbox, "after-crash"), old_name);
}

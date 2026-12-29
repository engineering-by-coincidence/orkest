//! ork mcp: what a harness gets that asks for the tools, and what they do for its sessions.

use std::thread::sleep;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::harness::{HARNESSES, agent, event, name, prompt, send, session, sessions, stop};
use crate::support::{Conversation, Sandbox};

/// The session that calls, and another one.
const OWN: &str = "own";
const OTHER: &str = "other";

/// A harness that has started the server.
struct Client {
    harness: String,
    server: Conversation,
    asked: u64,
}

/// What the server writes for a request.
#[derive(Deserialize)]
struct Answer {
    id: u64,
    #[serde(alias = "error")]
    result: Value,
}

impl Client {
    fn new(sandbox: &Sandbox, harness: &str) -> Self {
        Self {
            harness: harness.to_owned(),
            server: sandbox.prepare(&["mcp", harness]).converse(),
            asked: 0,
        }
    }

    /// Sends a request, and returns its id.
    fn ask(&mut self, method: &str, params: &Value) -> u64 {
        self.asked += 1;
        let request = json!({
            "jsonrpc": "2.0",
            "id": self.asked,
            "method": method,
            "params": params,
        });
        self.server.say(request.to_string());
        self.asked
    }

    fn hear(&self) -> Answer {
        serde_json::from_str(&self.server.hear()).expect("it is an answer")
    }

    fn request(&mut self, method: &str, params: &Value) -> Value {
        let id = self.ask(method, params);
        let answer = self.hear();
        assert_eq!(answer.id, id);
        answer.result
    }

    /// Calls a tool for a session, as the harness does that, and returns the id of the request.
    fn start(&mut self, session: &str, tool: &str, arguments: &Value) -> u64 {
        let added = match self.harness.as_str() {
            "codex" => json!({ "sessionId": session, "threadId": "of a sub-agent" }),
            "antigravity" => json!({
                "antigravity.google/root_conversation_id": session,
                "antigravity.google/conversation_id": "of a sub-agent",
            }),
            _ => json!({ "claudecode/toolUseId": "toolu_1" }),
        };
        let call = json!({ "name": tool, "arguments": arguments, "_meta": added });
        self.ask("tools/call", &call)
    }

    /// The same, and returns what its agent reads.
    fn call(&mut self, session: &str, tool: &str, arguments: &Value) -> Result<String, String> {
        let id = self.start(session, tool, arguments);
        let answer = self.hear();
        assert_eq!(answer.id, id);
        read(&answer)
    }
}

/// What an agent reads, and whether its harness takes it for an error.
fn read(answer: &Answer) -> Result<String, String> {
    let part = |path| answer.result.pointer(path);
    assert_eq!(part("/content/0/type"), Some(&json!("text")));
    let text = part("/content/0/text").and_then(Value::as_str);
    let text = text.expect("it has a text").to_owned();
    if part("/isError") == Some(&json!(true)) {
        return Err(text);
    }
    Ok(text)
}

/// The session that calls, and one in another harness.
fn two(harness: &str) -> (Sandbox, &'static str) {
    let sandbox = Sandbox::new();
    let other = if harness == "codex" {
        "antigravity"
    } else {
        "codex"
    };
    send(&sandbox, harness, &prompt(harness, OWN, "/"));
    send(&sandbox, other, &prompt(other, OTHER, "/bin"));
    (sandbox, other)
}

#[test]
fn a_client_learns_what_there_is() {
    let sandbox = Sandbox::new();
    for (harness, focus) in [
        ("claude-code", "the ork tool `focus`"),
        ("codex", "the ork tool `focus`"),
        ("antigravity", "`ork focus '...'`"),
    ] {
        let mut client = Client::new(&sandbox, harness);
        // Newer clients begin with this one, and go on with the next if there is no such method.
        assert_eq!(
            client.request("server/discover", &json!({}))["code"],
            -32601
        );
        let hello = json!({ "protocolVersion": "2025-11-25", "capabilities": {} });
        let server = client.request("initialize", &hello);
        assert_eq!(server["protocolVersion"], "2025-11-25");
        assert_eq!(server["capabilities"], json!({ "tools": {} }));
        assert_eq!(server["serverInfo"]["name"], "ork");
        let text = server["instructions"].as_str().unwrap();
        assert!(text.contains(focus), "{text}");
        assert!(
            text.contains("separate worktree") && text.contains("topic"),
            "{text}"
        );
        for command in [
            "`gate -- <command>`", "`--exclusive`", "`run`", "`consult`", "`models`", "`quota`",
        ] {
            assert!(
                text.contains(command),
                "{harness} missing {command} in {text}"
            );
        }

        // This one needs no answer, so the next answer is for the next request.
        let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        client.server.say(note.to_string());
        assert_eq!(client.request("ping", &Value::Null), json!({}));
        let tools = client.request("tools/list", &json!({}))["tools"].take();
        let names = tools.as_array().unwrap().iter().map(|tool| &tool["name"]);
        let names: Vec<_> = names.collect();
        let expected = ["status", "focus", "mail_send", "mail_read", "mail_ack"];
        // In Antigravity a message is read once it is shown, so the last one has no use there.
        let count = if harness == "antigravity" { 4 } else { 5 };
        assert_eq!(names, expected[..count]);
    }
}

#[test]
fn there_is_nothing_for_a_worker() {
    let sandbox = Sandbox::new();
    let server = sandbox.prepare(&["mcp", "codex"]).env("ORK_RUN", "1");
    let mut client = Client {
        harness: "codex".to_owned(),
        server: server.converse(),
        asked: 0,
    };
    let server = client.request("initialize", &json!({ "protocolVersion": "2025-11-25" }));
    assert_eq!(server["instructions"], Value::Null);
    let tools = client.request("tools/list", &json!({}));
    assert_eq!(tools, json!({ "tools": [] }));
}

#[test]
fn a_session_says_what_it_does_and_sees_the_others() {
    for (harness, _) in HARNESSES {
        let (sandbox, other) = two(harness);
        let mut client = Client::new(&sandbox, harness);
        let own = name(&sandbox, OWN);
        let text = json!({ "text": "fixing the\nparser" });
        let said = client.call(OWN, "focus", &text).unwrap();
        assert_eq!(said, format!("{own}: fixing the parser"));

        let status = client.call(OWN, "status", &json!({})).unwrap();
        for part in [
            &format!("{own} (you)  working "),
            "  fixing the parser\n",
            &name(&sandbox, OTHER),
            "\ngate: free",
        ] {
            assert!(status.contains(part), "{part:?} in {status}");
        }

        let long = json!({ "text": "x".repeat(101) });
        let error = "error: could not set the text: it has 101 characters, and 100 fit";
        assert_eq!(client.call(OWN, "focus", &long), Err(error.to_owned()));
        assert_eq!(sessions(&sandbox).len(), 2, "{other}");
    }
}

#[test]
fn two_sessions_write_to_each_other() {
    for (harness, _) in HARNESSES {
        let (sandbox, other) = two(harness);
        let mut client = Client::new(&sandbox, harness);
        let own = name(&sandbox, OWN);
        let to = name(&sandbox, OTHER);
        let letter = json!({ "to": to, "text": "Are you changing the parser?" });
        let sent = client.call(OWN, "mail_send", &letter).unwrap();
        assert_eq!(
            sent,
            format!(
                "{to} is working, and reads this on the way or when its turn ends. If the turn is \
                 broken off, it reads this with its next prompt"
            )
        );
        let text = send(&sandbox, other, &stop(other, OTHER)).unwrap();
        assert!(
            text.contains(&format!("\n{own} ({harness}) wrote ")),
            "{text}"
        );
        assert!(
            text.contains("\n> Are you changing the parser?\n"),
            "{text}"
        );

        let nothing = Ok("no mail".to_owned());
        assert_eq!(client.call(OWN, "mail_read", &json!({})), nothing);
        agent(&sandbox, other, OTHER, &["mail", "send", &own, "No."]).run();
        let text = client.call(OWN, "mail_read", &json!({})).unwrap();
        assert!(text.contains(&format!("{to} ({other}) wrote ")), "{text}");
        assert!(text.contains("\n> No.\n"), "{text}");
        // In Antigravity a hook would come before the agent could do this.
        if harness != "antigravity" {
            assert!(text.ends_with("with the ork tool `mail_ack`."), "{text}");
            let id = text.split(['[', ']']).nth(1).unwrap();
            let ids = json!({ "ids": [id] });
            let read = Ok(format!("read: {id}"));
            assert_eq!(client.call(OWN, "mail_ack", &ids), read);
        }
        let none = client.call(OWN, "mail_ack", &json!({ "ids": [] }));
        let error = "error: this session has no message with the id ``";
        assert_eq!(none, Err(error.to_owned()));
        assert_eq!(client.call(OWN, "mail_read", &json!({})), nothing);

        // Nobody else can start a turn for this one.
        let quiet = json!({ "to": to, "text": "By the way", "quiet": true });
        send(&sandbox, other, &stop(other, OTHER));
        let sent = client.call(OWN, "mail_send", &quiet).unwrap();
        assert!(sent.ends_with(": quiet messages start no turn"), "{sent}");
    }
}

#[test]
fn mail_send_accepts_a_harness_id_and_refuses_user() {
    let (sandbox, _) = two("codex");
    let mut client = Client::new(&sandbox, "codex");
    let by_id = json!({ "to": OTHER, "text": "By id", "quiet": true });
    assert!(client.call(OWN, "mail_send", &by_id).is_ok());
    let to_user = json!({ "to": "user", "text": "Reply" });
    assert!(client.call(OWN, "mail_send", &to_user).is_err());
}

#[test]
fn a_call_that_waits_for_mail_holds_up_no_other() {
    let (sandbox, other) = two("codex");
    let mut client = Client::new(&sandbox, "codex");
    let waiting = client.start(OWN, "mail_read", &json!({ "wait": 9 }));
    let status = client.start(OWN, "status", &json!({}));
    assert_eq!(client.hear().id, status);
    let own = name(&sandbox, OWN);
    agent(&sandbox, other, OTHER, &["mail", "send", &own, "Here."]).run();
    let answer = client.hear();
    assert_eq!(answer.id, waiting);
    let text = read(&answer).unwrap();
    assert!(text.contains("\n> Here.\n"), "{text}");
}

#[test]
fn a_call_that_was_cancelled_takes_no_message() {
    let (sandbox, other) = two("antigravity");
    let mut client = Client::new(&sandbox, "antigravity");
    let waiting = client.start(OWN, "mail_read", &json!({ "wait": 9 }));
    let cancel = json!({
        "jsonrpc": "2.0",
        "method": "notifications/cancelled",
        "params": { "requestId": waiting, "reason": "context canceled" },
    });
    client.server.say(cancel.to_string());
    client.request("ping", &Value::Null);
    let own = name(&sandbox, OWN);
    agent(&sandbox, other, OTHER, &["mail", "send", &own, "Here."]).run();
    // A call that goes on has looked for mail by then.
    sleep(Duration::from_millis(300));
    let next = prompt("antigravity", OWN, "/");
    let text = send(&sandbox, "antigravity", &next).unwrap();
    assert!(text.contains("\n> Here.\n"), "{text}");
    // Nobody waits for its answer, so the next one is for another request.
    client.request("ping", &Value::Null);

    // One that has its id later is not cancelled.
    agent(&sandbox, other, OTHER, &["mail", "send", &own, "Again."]).run();
    client.asked = waiting - 1;
    let text = client.call(OWN, "mail_read", &json!({})).unwrap();
    assert!(text.contains("\n> Again.\n"), "{text}");
}

#[test]
fn calls_at_the_same_time_do_not_disturb_each_other() {
    let (sandbox, other) = two("codex");
    let mut client = Client::new(&sandbox, "codex");
    let to = name(&sandbox, OTHER);
    for count in 0..20 {
        let letter = json!({ "to": to, "text": format!("message {count}"), "quiet": true });
        client.start(OWN, "mail_send", &letter);
        client.start(OWN, "focus", &json!({ "text": "sending" }));
    }
    for _ in 0..40 {
        read(&client.hear()).unwrap();
    }
    let text = send(&sandbox, other, &prompt(other, OTHER, "/bin")).unwrap();
    for count in 0..20 {
        assert!(text.contains(&format!("\n> message {count}\n")), "{text}");
    }
}

#[test]
fn nothing_waits_when_the_harness_has_gone() {
    let (sandbox, _) = two("codex");
    let call = json!({
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "mail_read",
            "arguments": { "wait": 50 },
            "_meta": { "sessionId": OWN },
        },
    });
    let server = sandbox.prepare(&["mcp", "codex"]);
    let run = server.input(&format!("{call}\n")).run();
    assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""));
    assert!(run.stdout.contains("no mail"), "{}", run.stdout);
}

#[test]
fn a_new_session_in_the_same_window_takes_over() {
    let sandbox = Sandbox::new();
    let mut client = Client::new(&sandbox, "claude-code");
    for id in ["first", "second"] {
        send(&sandbox, "claude-code", &prompt("claude-code", id, "/"));
        let text = json!({ "text": id });
        let own = name(&sandbox, id);
        assert_eq!(
            client.call(id, "focus", &text),
            Ok(format!("{own}: {id}")),
            "the process is the same"
        );
        assert_eq!(session(&sandbox)["focus"], id);
        send(
            &sandbox,
            "claude-code",
            &event("SessionEnd", id, Value::Null),
        );
    }
}

#[test]
fn a_call_that_cannot_be_done_says_why() {
    let sandbox = Sandbox::new();
    for (harness, _) in HARNESSES {
        let mut client = Client::new(&sandbox, harness);
        let status = client.call(OWN, "status", &json!({})).unwrap();
        assert_eq!(status, "no open sessions\ngate: free");
        let text = json!({ "text": "fixing the parser" });
        let error = client.call(OWN, "focus", &text).unwrap_err();
        assert!(error.contains("have not reported this session"), "{error}");
    }

    let mut client = Client::new(&sandbox, "codex");
    for (tool, arguments, problem) in [
        ("mail", json!({}), "unknown variant `mail`"),
        ("focus", Value::Null, "invalid type: null"),
        ("focus", json!({}), "missing field `text`"),
        ("mail_ack", json!({ "ids": "1" }), "expected a sequence"),
    ] {
        let error = client.call(OWN, tool, &arguments).unwrap_err();
        assert!(
            error.starts_with("error: could not read the call"),
            "{error}"
        );
        assert!(error.contains(problem), "{error}");
    }
    client.ask("tools/call", &json!([]));
    assert!(read(&client.hear()).is_err());

    let error = json!({ "code": -32700, "message": "this is no message" });
    let expected = json!({ "jsonrpc": "2.0", "id": null, "error": error });
    for line in [&b"hello"[..], b"{ \"id\": 1, \"method\": \"\xff\" }"] {
        client.server.say(line);
        let answer = client.server.hear();
        assert_eq!(serde_json::from_str::<Value>(&answer).unwrap(), expected);
    }
}

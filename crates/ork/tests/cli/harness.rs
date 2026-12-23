//! A stand-in for the harnesses: the events that they send, and what their agents read then.

use serde_json::{Value, json};

use crate::support::Sandbox;

/// The variable that tells a shell command its session, for each harness.
pub(crate) const HARNESSES: [(&str, &str); 3] = [
    ("claude-code", "CLAUDE_CODE_SESSION_ID"),
    ("codex", "CODEX_THREAD_ID"),
    ("antigravity", "ANTIGRAVITY_CONVERSATION_ID"),
];

/// An event of Claude Code or Codex. The other fields come on top.
pub(crate) fn event(name: &str, id: &str, other: Value) -> Value {
    let mut event = json!({ "hook_event_name": name, "session_id": id, "cwd": "/" });
    let fields = event.as_object_mut().expect("the event is an object");
    if let Value::Object(other) = other {
        fields.extend(other);
    }
    event
}

/// An event of Antigravity, from a conversation that the first of the two ids belongs to.
pub(crate) fn agy_event(name: &str, root: &str, id: &str) -> Value {
    json!({
        "hookEventName": name,
        "conversationId": id,
        "rootConversationId": root,
        "cwd": "/",
        "modelName": "gemini-4-hydrogen-low",
    })
}

/// The user of a session in this directory sends a prompt.
pub(crate) fn prompt(harness: &str, id: &str, directory: &str) -> Value {
    let mut prompt = match harness {
        "antigravity" => agy_event("PreInvocation", id, id),
        _ => event("UserPromptSubmit", id, Value::Null),
    };
    let cwd = prompt.get_mut("cwd").expect("every event has a directory");
    *cwd = json!(directory);
    prompt
}

/// Reports an event, and returns what the agent reads because of it. The test itself is the harness
/// that calls the hook, so it is still there after.
pub(crate) fn send(sandbox: &Sandbox, harness: &str, event: &Value) -> Option<String> {
    let hook = sandbox.prepare(&["hook", harness]);
    let run = hook.input(&event.to_string()).run();
    assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""), "{event}");
    if run.stdout.is_empty() {
        return None;
    }
    let answer: Value = serde_json::from_str(&run.stdout).expect("the answer is JSON");
    let text = if harness == "antigravity" {
        "/injectSteps/0/systemMessage/systemMessage"
    } else {
        let name = answer.pointer("/hookSpecificOutput/hookEventName");
        assert_eq!(name, event.get("hook_event_name"));
        "/hookSpecificOutput/additionalContext"
    };
    let text = answer.pointer(text).and_then(Value::as_str);
    Some(text.expect("the agent reads a text").to_owned())
}

/// The sessions that ork status lists.
pub(crate) fn sessions(sandbox: &Sandbox) -> Vec<Value> {
    let run = sandbox.ork(&["status", "--json"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let mut report: Value = serde_json::from_str(&run.stdout).expect("the report is JSON");
    match report.get_mut("sessions").map(Value::take) {
        Some(Value::Array(sessions)) => sessions,
        other => panic!("not a list: {other:?}"),
    }
}

/// The only one.
pub(crate) fn session(sandbox: &Sandbox) -> Value {
    let mut sessions = sessions(sandbox);
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    sessions.remove(0)
}

/// The name of the session with this id.
pub(crate) fn name(sandbox: &Sandbox, id: &str) -> String {
    let sessions = sessions(sandbox);
    let session = sessions.iter().find(|session| session["id"] == id);
    let name = session.and_then(|session| session["name"].as_str());
    name.expect("the session is listed").to_owned()
}

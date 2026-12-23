//! A stand-in for the harnesses: the events that they send, and what their agents read then.

use serde_json::{Value, json};

use crate::support::{Invocation, Sandbox};

/// The variable that tells a shell command its session, for each harness.
pub(crate) const HARNESSES: [(&str, &str); 3] = [
    ("claude-code", "CLAUDE_CODE_SESSION_ID"),
    ("codex", "CODEX_SESSION_ID"),
    ("antigravity", "ANTIGRAVITY_ROOT_CONVERSATION_ID"),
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

/// The agent has nothing more to say.
pub(crate) fn stop(harness: &str, id: &str) -> Value {
    match harness {
        "antigravity" => agy_event("Stop", id, id),
        _ => event("Stop", id, Value::Null),
    }
}

/// The agent is about to run a shell command.
pub(crate) fn command(harness: &str, id: &str, line: &str) -> Value {
    if harness == "antigravity" {
        let mut event = agy_event("PreToolUse", id, id);
        let call = json!({ "name": "run_command", "args": { "CommandLine": line } });
        let fields = event.as_object_mut().expect("the event is an object");
        fields.insert("toolCall".to_owned(), call);
        return event;
    }
    let call = json!({ "tool_name": "Bash", "tool_input": { "command": line } });
    event("PreToolUse", id, call)
}

/// The binary as the agent of a session starts it.
pub(crate) fn agent(sandbox: &Sandbox, harness: &str, id: &str, arguments: &[&str]) -> Invocation {
    let variable = HARNESSES.iter().find(|(name, _)| *name == harness);
    let (_, variable) = variable.expect("the harness is known");
    sandbox.prepare(arguments).env(variable, id)
}

/// How a text for the agents of a harness names something that ork does.
pub(crate) fn access(harness: &str, command: &str, tool: &str) -> String {
    match harness {
        "antigravity" => format!("`ork {command}`"),
        _ => format!("the ork tool `{tool}`"),
    }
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
    let name = event.get("hook_event_name");
    let is_stop = name.or(event.get("hookEventName")) == Some(&json!("Stop"));
    let decision = answer.get("decision").and_then(Value::as_str);
    let text = match (harness, is_stop) {
        ("codex", true) => {
            assert_eq!(decision, Some("block"));
            "/reason"
        }
        ("antigravity", true) => {
            assert_eq!(decision, Some("continue"));
            "/reason"
        }
        ("antigravity", false) => "/injectSteps/0/systemMessage/systemMessage",
        _ => {
            assert_eq!(answer.pointer("/hookSpecificOutput/hookEventName"), name);
            "/hookSpecificOutput/additionalContext"
        }
    };
    let text = answer.pointer(text).and_then(Value::as_str);
    if name == Some(&json!("SessionStart")) && text.is_none() {
        assert!(answer.pointer("/hookSpecificOutput/sessionTitle").is_some());
        return None;
    }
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

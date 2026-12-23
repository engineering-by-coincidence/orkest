//! Stand-ins for the CLIs that work without a person: what they print, and what they were told.

use std::fs;

use crate::support::Sandbox;

/// Each harness with the name of its program, and what that prints when its answer is ANSWER.
pub(crate) const WORKERS: [(&str, &str, &str); 4] = [
    (
        "claude-code",
        "claude",
        r#"{"type":"assistant","session_id":"s-1","message":{"content":[{"type":"text","text":"ANSWER"}]}}
{"type":"result","subtype":"success","is_error":false,"session_id":"s-1","result":"ANSWER"}"#,
    ),
    (
        "codex",
        "codex",
        r#"{"type":"thread.started","thread_id":"s-1"}
{"type":"item.completed","item":{"type":"agent_message","text":"ANSWER"}}
{"type":"turn.completed"}"#,
    ),
    (
        "antigravity",
        "agy",
        r#"{"event":"init","conversation_id":"s-1"}
{"event":"step_update","step_update":{"state":"DONE","step_type":"agent_response","text_delta":"ANSWER"}}
{"event":"result","result":{"status":"SUCCESS","response":"ANSWER"}}"#,
    ),
    (
        "opencode",
        "opencode",
        r#"{"type":"text","sessionID":"s-1","part":{"text":"ANSWER"}}
{"type":"step_finish","sessionID":"s-1","part":{"reason":"stop"}}"#,
    ),
];

/// Installs a program that notes how it was called, and then does what the test wants.
pub(crate) fn install(sandbox: &Sandbox, program: &str, then: &str) {
    let [words, variables, input] =
        ["words", "variables", "input"].map(|name| sandbox.path(name).display().to_string());
    let script = format!(
        "echo \"$*\" > '{words}'\n/usr/bin/env > '{variables}'\n/bin/cat > '{input}'\n{then}"
    );
    sandbox.script(&format!("bin/{program}"), &script);
}

/// A command for a shell that prints these lines.
pub(crate) fn print(lines: &str) -> String {
    format!("/bin/cat <<'END'\n{lines}\nEND")
}

/// How a program was called last. The paths in it begin with SANDBOX.
pub(crate) struct Call {
    pub(crate) words: String,
    /// All but those that every program has.
    pub(crate) variables: Vec<String>,
    pub(crate) input: String,
}

pub(crate) fn call(sandbox: &Sandbox) -> Call {
    let root = fs::canonicalize(sandbox.path("")).expect("the sandbox exists");
    let read = |name| {
        let text = fs::read_to_string(sandbox.path(name)).expect("the program was called");
        text.replace(&root.display().to_string(), "SANDBOX")
    };
    let usual = ["HOME=", "OLDPWD=", "PATH=", "SHLVL=", "_="];
    let variables = read("variables");
    let variables = variables.lines();
    let variables = variables.filter(|line| !usual.iter().any(|it| line.starts_with(it)));
    let mut variables: Vec<_> = variables.map(str::to_owned).collect();
    variables.sort_unstable();
    Call {
        words: read("words").trim_end().to_owned(),
        variables,
        input: read("input"),
    }
}

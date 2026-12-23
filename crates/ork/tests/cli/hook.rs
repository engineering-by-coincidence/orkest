//! ork hook, with events as the harnesses send them.

use std::os::unix::fs::symlink;
use std::path::Path;

use serde_json::{Value, json};

use crate::harness::{event, name, session};
use crate::support::{Run, Sandbox};

fn before_shell(command: &str) -> String {
    json!({
        "session_id": "ccbe4032-68f4-480e-aefd-2b74383198d2",
        "transcript_path": null,
        "cwd": "/work/project",
        "permission_mode": "default",
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": { "command": command, "description": "Run the tests" },
        "tool_use_id": "toolu_1",
    })
    .to_string()
}

fn hook(event: &str) -> Run {
    let sandbox = Sandbox::new();
    sandbox.prepare(&["hook", "claude-code"]).input(event).run()
}

#[test]
fn a_heavy_command_is_refused_with_what_to_do_instead() {
    let run = hook(&before_shell("cd web && yarn test | tail -5"));
    // Any other exit code would make the harness ignore the answer, or show it as a crash.
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let answer: Value = serde_json::from_str(&run.stdout).unwrap();
    let decision = &answer["hookSpecificOutput"];
    assert_eq!(decision["hookEventName"], "PreToolUse");
    assert_eq!(decision["permissionDecision"], "deny");
    let reason = decision["permissionDecisionReason"].as_str().unwrap();
    assert!(reason.contains("`ork gate -- yarn test`"), "{reason}");

    let codex = Sandbox::new()
        .prepare(&["hook", "codex"])
        .input(&before_shell("cd web && yarn test | tail -5"))
        .run();
    assert_eq!((codex.code, codex.stdout), (Some(0), run.stdout));
}

#[test]
fn antigravity_is_answered_in_its_own_words() {
    let hook = |line: &str| {
        let event = json!({
            "hookEventName": "PreToolUse",
            "cwd": "/work/project",
            "conversationId": "a3e73e79-0000-4000-8000-000000000000",
            "stepIdx": 4,
            "toolCall": { "id": "1", "name": "run_command", "args": { "CommandLine": line } },
        });
        let sandbox = Sandbox::new();
        let hook = sandbox.prepare(&["hook", "antigravity"]);
        hook.input(&event.to_string()).run()
    };
    let refused = hook("yarn test");
    assert_eq!(refused.code, Some(0), "{}", refused.stderr);
    let answer: Value = serde_json::from_str(&refused.stdout).unwrap();
    assert_eq!(answer["decision"], "deny");
    let reason = answer["reason"].as_str().unwrap();
    assert!(reason.contains("`ork gate -- yarn test`"), "{reason}");

    let allowed = hook("yarn test src/a.test.ts");
    assert_eq!((allowed.code, allowed.stdout.as_str()), (Some(0), ""));
}

#[test]
fn the_refusal_uses_the_name_ork_was_installed_under() {
    let sandbox = Sandbox::new();
    let installed = sandbox.path("ork2");
    symlink(env!("CARGO_BIN_EXE_ork"), &installed).unwrap();
    // The second one waits in the queue of another program, where it keeps nobody out of this one.
    for command in ["yarn test", "ork gate --heavy -- yarn test"] {
        let run = sandbox
            .program(installed.to_str().unwrap(), &["hook", "claude-code"])
            .input(&before_shell(command))
            .run();
        assert!(
            run.stdout.contains("`ork2 gate -- yarn test`"),
            "{command}: {}",
            run.stdout
        );
    }
}

#[test]
fn everything_else_goes_ahead_without_a_word() {
    let other_tool = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Read",
        "tool_input": { "file_path": "/work/yarn test" },
    });
    let other_event = json!({ "hook_event_name": "SessionStart", "source": "startup" });
    for event in [
        before_shell("yarn test src/a.test.ts"),
        before_shell("ork gate -- yarn test"),
        other_tool.to_string(),
        other_event.to_string(),
    ] {
        let run = hook(&event);
        assert_eq!(run.code, Some(0), "{event}: {}", run.stderr);
        assert_eq!(
            (run.stdout.as_str(), run.stderr.as_str()),
            ("", ""),
            "{event}"
        );
    }
}

#[test]
fn the_gate_is_ready_again_after_its_directory_was_cleared() {
    let sandbox = Sandbox::new();
    let hook = |home: &Path| {
        let hook = sandbox.prepare(&["hook", "claude-code"]);
        let run = hook.env("ORK_HOME", home).input(&before_shell("ls")).run();
        (run.code, run.stdout + &run.stderr)
    };
    let silent = (Some(0), String::new());
    assert_eq!(hook(&sandbox.path("home")), silent);
    assert!(sandbox.path("home/gate/lock").is_file());
    // Nothing can be created inside a file, and no mail is in there. The command runs all the same.
    let (code, text) = hook(&sandbox.path("home/gate/lock"));
    assert_eq!(code, Some(1));
    let start = "error: could not open the mailbox: ";
    assert!(text.starts_with(start), "{text}");
}

#[test]
fn claude_code_gets_the_name_of_a_session_without_a_title() {
    let sandbox = Sandbox::new();
    let call = |harness: &str, input: &Value| {
        sandbox
            .prepare(&["hook", harness])
            .input(&input.to_string())
            .run()
            .stdout
    };
    let start = event("SessionStart", "first", json!({ "source": "startup" }));
    let answer: Value = serde_json::from_str(&call("claude-code", &start)).unwrap();
    let first = name(&sandbox, "first");
    assert_eq!(
        answer,
        json!({
            "hookSpecificOutput": {
                "hookEventName": "SessionStart",
                "sessionTitle": first,
            }
        })
    );

    // One that the user has chosen stays as it is.
    let titled = event(
        "SessionStart",
        "first",
        json!({ "source": "resume", "session_title": "parser rewrite" }),
    );
    assert_eq!(call("claude-code", &titled), "");

    // After /clear the new session has no title yet, and gets the kept name.
    call(
        "claude-code",
        &event("SessionEnd", "first", json!({ "reason": "clear" })),
    );
    let cleared = event("SessionStart", "second", json!({ "source": "clear" }));
    let answer: Value = serde_json::from_str(&call("claude-code", &cleared)).unwrap();
    assert_eq!(answer["hookSpecificOutput"]["sessionTitle"], first);
    assert_eq!(session(&sandbox)["id"], "second");

    // Codex has nothing like it.
    let codex = event("SessionStart", "third", json!({ "source": "startup" }));
    assert_eq!(call("codex", &codex), "");
}

#[test]
fn a_failing_hook_never_blocks() {
    let sandbox = Sandbox::new();
    let heavy = before_shell("yarn test");
    for (arguments, event) in [
        (&["hook", "codex"][..], "not json"),
        (&["hook", "codex"], ""),
        (&["hook"], &heavy),
        (&["hook", "no-such-harness"], &heavy),
        (&["hook", "codex", "extra"], &heavy),
        (&["--unknown", "hook", "codex"], &heavy),
    ] {
        let run = sandbox.prepare(arguments).input(event).run();
        // Code 2 would block the command. This one lets it run.
        assert_eq!(run.code, Some(1), "{arguments:?}");
        assert_eq!(run.stdout, "", "{arguments:?}");
        assert!(run.stderr.starts_with("error: "), "{}", run.stderr);
    }
}

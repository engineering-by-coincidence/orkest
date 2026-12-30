//! ork hook, with events as the harnesses send them.

use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::Path;

use serde_json::{Value, json};

use crate::harness::{HARNESSES, access, agent, event, name, prompt, send, session};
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
fn ork_names_stay_internal_across_start_resume_and_clear() {
    let sandbox = Sandbox::new();
    let call = |input: &Value| {
        let run = sandbox
            .prepare(&["hook", "claude-code"])
            .input(&input.to_string())
            .run();
        assert_eq!((run.code, run.stdout.as_str()), (Some(0), ""));
    };
    call(&event(
        "SessionStart",
        "first",
        json!({ "source": "startup" }),
    ));
    let first = name(&sandbox, "first");
    call(&event(
        "SessionStart",
        "first",
        json!({
            "source": "resume", "session_title": "Parser rewrite"
        }),
    ));
    call(&event("SessionEnd", "first", json!({ "reason": "clear" })));
    call(&event(
        "SessionStart",
        "second",
        json!({ "source": "clear" }),
    ));
    assert_eq!(session(&sandbox)["id"], "second");
    assert_eq!(name(&sandbox, "second"), first);
}

#[test]
fn only_an_exact_ork_title_can_be_replaced_by_the_agents_focus() {
    let sandbox = Sandbox::new();
    let ask = |title: &str| {
        let input = event(
            "UserPromptSubmit",
            "s",
            json!({
                "session_title": title, "prompt": "private content"
            }),
        );
        let run = sandbox
            .prepare(&["hook", "claude-code"])
            .input(&input.to_string())
            .run();
        assert_eq!(run.code, Some(0));
        run.stdout
    };
    let first: Value = serde_json::from_str(&ask("")).unwrap();
    assert!(first["hookSpecificOutput"].get("sessionTitle").is_none());
    let internal = name(&sandbox, "s");
    assert_eq!(ask(&internal), "");
    let topic = "Restore usage after window changes";
    assert_eq!(
        agent(&sandbox, "claude-code", "s", &["focus", topic])
            .run()
            .code,
        Some(0)
    );
    for protected in ["", "My own title", "another-project-01", topic] {
        assert_eq!(ask(protected), "");
    }
    let update: Value = serde_json::from_str(&ask(&internal)).unwrap();
    assert_eq!(
        update,
        json!({"hookSpecificOutput": {
            "hookEventName": "UserPromptSubmit", "sessionTitle": topic
        }})
    );
    assert_eq!(name(&sandbox, "s"), internal);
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

#[test]
fn every_harness_tells_what_ork_is_for_once_at_first_prompt_and_not_for_workers() {
    for (harness, _) in HARNESSES {
        let sandbox = Sandbox::new();
        let ork2 = sandbox.path("ork2");
        symlink(env!("CARGO_BIN_EXE_ork"), &ork2).unwrap();
        let call_ork2 = |input: &Value| {
            let run = sandbox
                .program(ork2.to_str().unwrap(), &["hook", harness])
                .input(&input.to_string())
                .run();
            assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""));
            run.stdout
        };
        let id = format!("solo-{harness}");
        let first = call_ork2(&prompt(harness, &id, "/bin"));
        let answer: Value = serde_json::from_str(&first).unwrap();
        let text = if harness == "antigravity" {
            answer["injectSteps"][0]["systemMessage"]["systemMessage"]
                .as_str()
                .unwrap()
        } else {
            answer["hookSpecificOutput"]["additionalContext"]
                .as_str()
                .unwrap()
        };
        if harness != "antigravity" {
            assert!(text.len() <= 700, "{harness}: {} bytes", text.len());
        }
        assert_ork2_guide(harness, text);
        // A second prompt in the same session does not repeat it.
        assert_eq!(call_ork2(&prompt(harness, &id, "/bin")), "");
    }

    // Workers of `ork run` and `ork consult` (`ORK_RUN` set) get none of it.
    let sandbox = Sandbox::new();
    for (harness, _) in HARNESSES {
        for input in [
            prompt(harness, "worker", "/"),
            event("SessionStart", "worker", json!({ "source": "compact" })),
        ] {
            let run = sandbox
                .prepare(&["hook", harness])
                .env("ORK_RUN", "1")
                .input(&input.to_string())
                .run();
            assert_eq!((run.code, run.stdout.as_str()), (Some(0), ""), "{harness}");
        }
    }
}

fn assert_ork2_guide(harness: &str, text: &str) {
    for part in [
        "`ork2 gate -- <command>`",
        "`--exclusive`",
        "`--benchmark`",
        "deferred (75)",
        ".worktrees/",
        "`ork2 run`",
        "`ork2 consult`",
        "`ork2 models`",
        "`ork2 quota`",
        "git status",
        "separate worktree",
        "--in",
        "read-only",
        "topic",
        "hc run --bg",
        "--label 'ork.focus=",
        "`ork2 <command> --help`",
        &access(harness, "status", "status").replace("`ork ", "`ork2 "),
        &access(harness, "mail send <name> '...'", "mail_send").replace("`ork ", "`ork2 "),
    ] {
        assert!(
            text.contains(part),
            "{harness} missing {part:?} in:\n{text}"
        );
    }
}

#[test]
fn compaction_and_clear_repeat_what_ork_is_for_without_compaction_changing_state() {
    for harness in ["claude-code", "codex"] {
        let sandbox = Sandbox::new();
        let id = "work";
        let first = send(&sandbox, harness, &prompt(harness, id, "/")).unwrap();
        assert!(first.contains("`ork gate -- <command>`"), "{first}");
        agent(&sandbox, harness, id, &["focus", "mid-turn"]).run();
        send(
            &sandbox,
            harness,
            &event(
                "SubagentStart",
                id,
                json!({ "agent_id": "a1", "agent_type": "Explore" }),
            ),
        );
        let before_session = session(&sandbox);
        let session_file = fs::read_dir(sandbox.ork_home().join("sessions"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|ext| ext == "json"))
            .unwrap();
        let inode_before = fs::metadata(&session_file).unwrap().ino();

        // Compaction in the middle of work returns the guide and changes nothing on file.
        let compact = event(
            "SessionStart",
            id,
            json!({ "source": "compact", "model": "wrong-model", "cwd": "/tmp" }),
        );
        let compacted = send(&sandbox, harness, &compact).unwrap();
        assert!(compacted.len() <= 700, "{}", compacted.len());
        assert!(compacted.contains("`ork run`"), "{compacted}");
        assert!(compacted.contains("separate worktree"));
        assert_eq!(session(&sandbox), before_session, "{harness}");
        assert_eq!(fs::metadata(&session_file).unwrap().ino(), inode_before);
        assert_eq!(send(&sandbox, harness, &prompt(harness, id, "/")), None);

        // After `/clear`, the new session gets the guide once on its first prompt.
        let end_before_clear = if harness == "claude-code" {
            event("SessionEnd", id, json!({ "reason": "clear" }))
        } else {
            event("Stop", id, Value::Null)
        };
        send(&sandbox, harness, &end_before_clear);
        send(
            &sandbox,
            harness,
            &event(
                "SessionStart",
                "cleared",
                json!({ "source": "clear", "cwd": "/" }),
            ),
        );
        let after_clear = send(&sandbox, harness, &prompt(harness, "cleared", "/")).unwrap();
        assert!(after_clear.contains("`ork run`"), "{after_clear}");
        assert_eq!(
            send(&sandbox, harness, &prompt(harness, "cleared", "/")),
            None
        );
    }
}

#[test]
fn codex_background_memory_consolidation_leaves_no_session() {
    let sandbox = Sandbox::new();
    let default_memories = sandbox.user_home().join(".codex/memories");
    let custom_home = sandbox.path("custom-codex");
    let custom_memories = custom_home.join("memories/rollout_summaries");

    for (extra_env, cwd) in [
        (None, default_memories.to_str().unwrap()),
        (
            Some(("CODEX_HOME", custom_home.as_path())),
            custom_memories.to_str().unwrap(),
        ),
    ] {
        for payload in [
            event(
                "SessionStart",
                "mem",
                json!({ "source": "startup", "cwd": cwd }),
            ),
            prompt("codex", "mem", cwd),
            json!({
                "hook_event_name": "PreToolUse",
                "tool_name": "Bash",
                "tool_input": { "command": "python3 consolidate_temp.py" },
                "session_id": "mem",
                "cwd": cwd,
            }),
        ] {
            let mut call = sandbox.prepare(&["hook", "codex"]);
            if let Some((k, v)) = extra_env {
                call = call.env(k, v);
            }
            let run = call.input(&payload.to_string()).run();
            assert_eq!(
                (run.code, run.stdout.as_str(), run.stderr.as_str()),
                (Some(0), "", "")
            );
        }
    }
    assert_eq!(
        sandbox.ork(&["status"]).stdout,
        "no open sessions\ngate: free\n"
    );
}

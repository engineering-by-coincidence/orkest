//! Effort, running sub-agents, and sessions that survive /clear.

use std::fs;
use std::os::unix::fs::MetadataExt;

use serde_json::{Value, json};

use super::ID;
use crate::harness::{
    agent, agy_event, command, event, name, prompt, send, session, sessions, stop,
};
use crate::support::Sandbox;

/// The single session row in the plain text of `ork status`.
fn row(sandbox: &Sandbox) -> Vec<String> {
    let text = sandbox.ork(&["status"]).stdout;
    let (line, _) = text.split_once('\n').expect("there is a session row");
    line.split("  ").map(str::to_owned).collect()
}

#[test]
fn effort_stays_from_the_last_event_that_knew_it_in_claude_code() {
    let sandbox = Sandbox::new();
    let start = json!({ "source": "startup", "model": "claude-opus-4-7" });
    send(&sandbox, "claude-code", &event("SessionStart", ID, start));
    assert_eq!(session(&sandbox)["effort"], Value::Null);
    assert_eq!(row(&sandbox)[3], "claude-opus-4-7");

    send(&sandbox, "claude-code", &prompt("claude-code", ID, "/"));
    assert_eq!(session(&sandbox)["effort"], Value::Null);

    // A tool call carries the effort; a sub-agent's own model and effort do not overwrite it.
    let step = json!({ "model": "claude-opus-4-7", "effort": { "level": "high" } });
    send(&sandbox, "claude-code", &event("PostToolUse", ID, step));
    assert_eq!(session(&sandbox)["effort"], "high");
    assert_eq!(row(&sandbox)[3], "claude-opus-4-7 (high)");

    let sub = json!({
        "agent_id": "a1",
        "model": "claude-haiku-4-5",
        "effort": { "level": "low" },
    });
    send(&sandbox, "claude-code", &event("PostToolUse", ID, sub));
    assert_eq!(session(&sandbox)["model"], "claude-opus-4-7");
    assert_eq!(session(&sandbox)["effort"], "high");

    // Prompt and SessionStart carry none, so the last one stays until a new level arrives.
    send(&sandbox, "claude-code", &prompt("claude-code", ID, "/"));
    assert_eq!(session(&sandbox)["effort"], "high");
    let resume = json!({ "source": "resume" });
    send(&sandbox, "claude-code", &event("SessionStart", ID, resume));
    assert_eq!(session(&sandbox)["effort"], "high");

    let done = json!({ "effort": { "level": "max" } });
    send(&sandbox, "claude-code", &event("Stop", ID, done));
    assert_eq!(session(&sandbox)["effort"], "max");
    assert_eq!(row(&sandbox)[3], "claude-opus-4-7 (max)");
}

#[test]
fn codex_effort_comes_from_the_transcript_at_any_event_that_names_it() {
    let sandbox = Sandbox::new();
    let transcript = sandbox.path("transcript.jsonl");
    let write_turn = |effort: Value| {
        let line = json!({
            "type": "turn_context",
            "payload": { "model": "gpt-5.4", "effort": effort },
        });
        fs::write(&transcript, format!("{line}\n")).unwrap();
    };
    let submit = || {
        event(
            "UserPromptSubmit",
            ID,
            json!({ "model": "gpt-5.4", "transcript_path": transcript }),
        )
    };

    // Missing transcript: ignored.
    send(&sandbox, "codex", &submit());
    assert_eq!(session(&sandbox)["effort"], Value::Null);

    write_turn(json!("high"));
    send(&sandbox, "codex", &submit());
    assert_eq!(session(&sandbox)["effort"], "high");
    assert_eq!(row(&sandbox)[3], "gpt-5.4 (high)");

    // Later events read it again, because no prompt has to come before a change.
    write_turn(json!("low"));
    send(&sandbox, "codex", &event("Stop", ID, Value::Null));
    assert_eq!(session(&sandbox)["effort"], "high");
    let stop = event("Stop", ID, json!({ "transcript_path": transcript }));
    send(&sandbox, "codex", &stop);
    assert_eq!(session(&sandbox)["effort"], "low");

    // A new prompt with effort null resets it to unknown (the default effort).
    write_turn(json!(null));
    send(&sandbox, "codex", &submit());
    assert_eq!(session(&sandbox)["effort"], Value::Null);
    assert_eq!(row(&sandbox)[3], "gpt-5.4");
}

#[test]
fn antigravity_keeps_the_effort_in_the_model_name_alone() {
    let sandbox = Sandbox::new();
    let mut call = agy_event("PreInvocation", ID, ID);
    call["effort"] = json!({ "level": "high" });
    send(&sandbox, "antigravity", &call);
    assert_eq!(session(&sandbox)["model"], "gemini-4-hydrogen-low");
    assert_eq!(session(&sandbox)["effort"], Value::Null);
    assert_eq!(row(&sandbox)[3], "gemini-4-hydrogen-low");
}

#[test]
fn claude_code_tracks_sub_agents_and_prunes_them_at_stop() {
    let sandbox = Sandbox::new();
    send(&sandbox, "claude-code", &prompt("claude-code", ID, "/"));
    assert_eq!(session(&sandbox)["agents"], json!([]));

    let start_a1 = json!({ "agent_id": "a1", "agent_type": "Explore" });
    send(
        &sandbox,
        "claude-code",
        &event("SubagentStart", ID, start_a1),
    );
    let since_a1 = session(&sandbox)["agents"][0]["since"].as_u64().unwrap();
    assert_eq!(
        session(&sandbox)["agents"],
        json!([{ "id": "a1", "kind": "Explore", "since": since_a1 }])
    );
    assert!(
        row(&sandbox)[1].ends_with(" (1 sub-agent)"),
        "{:?}",
        row(&sandbox)
    );

    // Any other event of a sub-agent adds it too, without duplicating one already there.
    send(
        &sandbox,
        "claude-code",
        &event("PostToolUse", ID, json!({ "agent_id": "a2" })),
    );
    send(
        &sandbox,
        "claude-code",
        &event(
            "PostToolUse",
            ID,
            json!({ "agent_id": "a1", "agent_type": "Explore" }),
        ),
    );
    assert_eq!(session(&sandbox)["agents"][0]["since"], since_a1);
    assert_eq!(session(&sandbox)["agents"][1]["id"], "a2");
    assert_eq!(session(&sandbox)["agents"][1]["kind"], Value::Null);
    assert!(
        row(&sandbox)[1].ends_with(" (2 sub-agents)"),
        "{:?}",
        row(&sandbox)
    );

    // SubagentStop removes that one; a prompt in Claude Code keeps the rest.
    send(
        &sandbox,
        "claude-code",
        &event("SubagentStop", ID, json!({ "agent_id": "a1" })),
    );
    send(&sandbox, "claude-code", &prompt("claude-code", ID, "/"));
    assert_eq!(session(&sandbox)["agents"].as_array().unwrap().len(), 1);

    // Stop of the session keeps only those still running in background_tasks.
    send(
        &sandbox,
        "claude-code",
        &event(
            "SubagentStart",
            ID,
            json!({ "agent_id": "a3", "agent_type": "Plan" }),
        ),
    );
    let tasks = json!([
        { "id": "a3", "type": "subagent", "status": "running" },
        { "id": "a2", "type": "subagent", "status": "completed" },
        { "id": "s1", "type": "shell", "status": "running" },
    ]);
    send(
        &sandbox,
        "claude-code",
        &event("Stop", ID, json!({ "background_tasks": tasks })),
    );
    let agents = session(&sandbox)["agents"].as_array().unwrap().clone();
    assert_eq!(agents.len(), 1);
    assert_eq!(
        (&agents[0]["id"], &agents[0]["kind"]),
        (&json!("a3"), &json!("Plan"))
    );
}

#[test]
fn codex_and_antigravity_clear_sub_agents_at_a_prompt_until_their_next_event() {
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", ID, "/"));
    for (id, kind) in [("a1", Some("explorer")), ("a2", None)] {
        let mut sub = json!({ "agent_id": id });
        if let Some(kind) = kind {
            sub["agent_type"] = json!(kind);
        }
        send(&sandbox, "codex", &event("SubagentStart", ID, sub));
    }
    // Parent Stop in Codex leaves the session idle while its sub-agents stay listed.
    send(&sandbox, "codex", &stop("codex", ID));
    assert_eq!(session(&sandbox)["state"], "idle");
    assert!(row(&sandbox)[1].ends_with(" (2 sub-agents)"));

    // A user prompt empties the list; the one still running comes back with its next event.
    send(&sandbox, "codex", &prompt("codex", ID, "/"));
    assert_eq!(session(&sandbox)["agents"], json!([]));
    let mut bash = command("codex", ID, "ls");
    bash["agent_id"] = json!("a2");
    bash["agent_type"] = json!("worker");
    send(&sandbox, "codex", &bash);
    assert_eq!(session(&sandbox)["agents"][0]["id"], "a2");
    assert_eq!(session(&sandbox)["agents"][0]["kind"], "worker");
    send(
        &sandbox,
        "codex",
        &event("SubagentStop", ID, json!({ "agent_id": "a2" })),
    );
    assert_eq!(session(&sandbox)["agents"], json!([]));

    // Antigravity sub-agents have their own conversationId under the parent's rootConversationId.
    let sandbox = Sandbox::new();
    send(&sandbox, "antigravity", &agy_event("PreInvocation", ID, ID));
    send(
        &sandbox,
        "antigravity",
        &agy_event("PreInvocation", ID, "sub-1"),
    );
    send(
        &sandbox,
        "antigravity",
        &agy_event("PreInvocation", ID, "sub-2"),
    );
    assert_eq!(session(&sandbox)["agents"].as_array().unwrap().len(), 2);
    send(&sandbox, "antigravity", &agy_event("Stop", ID, ID));
    send(&sandbox, "antigravity", &agy_event("PreInvocation", ID, ID));
    assert_eq!(session(&sandbox)["agents"], json!([]));
    let mut sub_cmd = command("antigravity", "sub-2", "ls");
    sub_cmd["rootConversationId"] = json!(ID);
    send(&sandbox, "antigravity", &sub_cmd);
    assert_eq!(session(&sandbox)["agents"][0]["id"], "sub-2");
    send(&sandbox, "antigravity", &agy_event("Stop", ID, "sub-2"));
    assert_eq!(session(&sandbox)["agents"], json!([]));
}

#[test]
fn mid_turn_prompts_keep_sub_agents_until_a_new_turn_begins() {
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", ID, "/"));
    let sub = json!({ "agent_id": "a1", "agent_type": "explorer" });
    send(&sandbox, "codex", &event("SubagentStart", ID, sub));
    // Adding a user message while the parent works does not drop running sub-agents.
    send(&sandbox, "codex", &prompt("codex", ID, "/"));
    assert_eq!(session(&sandbox)["agents"].as_array().unwrap().len(), 1);
    send(&sandbox, "codex", &event("Interrupt", ID, Value::Null));
    send(&sandbox, "codex", &prompt("codex", ID, "/"));
    assert_eq!(session(&sandbox)["agents"], json!([]));

    // Antigravity sends PreInvocation before every model step of a turn.
    let sandbox = Sandbox::new();
    send(&sandbox, "antigravity", &agy_event("PreInvocation", ID, ID));
    for sub in ["sub-1", "sub-2"] {
        send(
            &sandbox,
            "antigravity",
            &agy_event("PreInvocation", ID, sub),
        );
    }
    send(&sandbox, "antigravity", &agy_event("PreInvocation", ID, ID));
    assert_eq!(session(&sandbox)["agents"].as_array().unwrap().len(), 2);
    let cancelled = json!({ "terminationReason": "USER_CANCELED" });
    let mut stop_parent = agy_event("Stop", ID, ID);
    stop_parent
        .as_object_mut()
        .unwrap()
        .extend(cancelled.as_object().unwrap().clone());
    send(&sandbox, "antigravity", &stop_parent);
    send(&sandbox, "antigravity", &agy_event("PreInvocation", ID, ID));
    assert_eq!(session(&sandbox)["agents"], json!([]));
}

#[test]
fn tool_calls_that_change_nothing_do_not_rewrite_the_session_file() {
    let sandbox = Sandbox::new();
    send(&sandbox, "claude-code", &prompt("claude-code", ID, "/"));
    let step = json!({ "model": "claude-opus-4-7", "effort": { "level": "high" } });
    send(
        &sandbox,
        "claude-code",
        &event("PostToolUse", ID, step.clone()),
    );
    send(
        &sandbox,
        "claude-code",
        &event(
            "SubagentStart",
            ID,
            json!({ "agent_id": "a1", "agent_type": "Explore" }),
        ),
    );
    let inode = || {
        let mut entries = fs::read_dir(sandbox.ork_home().join("sessions")).unwrap();
        entries.next().unwrap().unwrap().metadata().unwrap().ino()
    };
    let before = inode();
    send(&sandbox, "claude-code", &event("PostToolUse", ID, step));
    send(&sandbox, "claude-code", &command("claude-code", ID, "ls"));
    send(
        &sandbox,
        "claude-code",
        &event(
            "PostToolUse",
            ID,
            json!({ "agent_id": "a1", "agent_type": "Explore" }),
        ),
    );
    assert_eq!(inode(), before);
}

#[test]
fn claude_code_keeps_name_and_drops_turn_state_across_clear() {
    let sandbox = Sandbox::new();
    send(&sandbox, "claude-code", &prompt("claude-code", "old", "/"));
    agent(&sandbox, "claude-code", "old", &["focus", "old task"]).run();
    send(
        &sandbox,
        "claude-code",
        &event("SubagentStart", "old", json!({ "agent_id": "a1" })),
    );
    let old_name = name(&sandbox, "old");

    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", "old", json!({ "reason": "clear" })),
    );
    // Another process starting with source=clear cannot steal it.
    let ork = env!("CARGO_BIN_EXE_ork");
    let other = sandbox.program("/bin/sh", &["-c", "\"$0\" hook claude-code; exit", ork]);
    let foreign = event("SessionStart", "foreign", json!({ "source": "clear" }));
    assert_eq!(other.input(&foreign.to_string()).run().code, Some(0));

    send(
        &sandbox,
        "claude-code",
        &event("SessionStart", "new", json!({ "source": "clear" })),
    );
    let after = session(&sandbox);
    assert_eq!(after["id"], "new");
    assert_eq!(after["name"], old_name);
    assert_eq!(after["state"], "idle");
    assert_eq!(after["focus"], Value::Null);
    assert_eq!(after["agents"], json!([]));
}

#[test]
fn clear_take_over_keeps_model_and_effort_unless_the_event_names_new_ones() {
    let sandbox = Sandbox::new();
    let step = json!({ "model": "claude-opus-4-7", "effort": { "level": "high" } });
    send(&sandbox, "claude-code", &prompt("claude-code", "old", "/"));
    send(&sandbox, "claude-code", &event("PostToolUse", "old", step));
    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", "old", json!({ "reason": "clear" })),
    );
    send(
        &sandbox,
        "claude-code",
        &event("SessionStart", "new", json!({ "source": "clear" })),
    );
    assert_eq!(session(&sandbox)["model"], "claude-opus-4-7");
    assert_eq!(session(&sandbox)["effort"], "high");
    assert_eq!(row(&sandbox)[3], "claude-opus-4-7 (high)");

    // When SessionStart after /clear names another model or effort, the event wins.
    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", "new", json!({ "reason": "clear" })),
    );
    let changed = json!({
        "source": "clear",
        "model": "claude-sonnet-4-6",
        "effort": { "level": "low" },
    });
    send(
        &sandbox,
        "claude-code",
        &event("SessionStart", "newer", changed),
    );
    assert_eq!(row(&sandbox)[3], "claude-sonnet-4-6 (low)");

    // Codex keeps the old effort across /clear while accepting a new model on SessionStart.
    let codex = Sandbox::new();
    let transcript = codex.path("transcript.jsonl");
    let turn = json!({ "type": "turn_context", "payload": { "effort": "high" } });
    fs::write(&transcript, format!("{turn}\n")).unwrap();
    let submit = json!({ "model": "gpt-5.4", "transcript_path": transcript });
    send(&codex, "codex", &event("UserPromptSubmit", "old", submit));
    send(&codex, "codex", &stop("codex", "old"));
    let clear = json!({ "source": "clear", "model": "gpt-5.4-mini" });
    send(&codex, "codex", &event("SessionStart", "new", clear));
    assert_eq!(row(&codex)[3], "gpt-5.4-mini (high)");
}

#[test]
fn codex_takes_over_across_clear_only_when_one_non_working_session_matches() {
    // One idle (or interrupted) session in the same directory is taken over; another directory stays.
    for end_event in ["Stop", "Interrupt"] {
        let sandbox = Sandbox::new();
        send(&sandbox, "codex", &prompt("codex", "old", "/"));
        agent(&sandbox, "codex", "old", &["focus", "old task"]).run();
        send(&sandbox, "codex", &event(end_event, "old", Value::Null));
        send(&sandbox, "codex", &prompt("codex", "other-dir", "/bin"));
        send(
            &sandbox,
            "codex",
            &event("Stop", "other-dir", json!({ "cwd": "/bin" })),
        );
        let old_name = name(&sandbox, "old");

        let clear = event(
            "SessionStart",
            "new",
            json!({ "source": "clear", "cwd": "/" }),
        );
        send(&sandbox, "codex", &clear);
        assert_eq!(sessions(&sandbox).len(), 2);
        assert_eq!(name(&sandbox, "new"), old_name);
        let new_session = sessions(&sandbox)
            .into_iter()
            .find(|it| it["id"] == "new")
            .unwrap();
        assert_eq!(new_session["focus"], Value::Null);

        // Late SessionEnd of the old id 60s later does no harm.
        send(&sandbox, "codex", &event("SessionEnd", "old", Value::Null));
        assert_eq!(name(&sandbox, "new"), old_name);
    }

    // Working session, or two idle sessions in the same directory, or Antigravity: new session.
    let busy = Sandbox::new();
    send(&busy, "codex", &prompt("codex", "old", "/"));
    let old_name = name(&busy, "old");
    send(
        &busy,
        "codex",
        &event(
            "SessionStart",
            "new",
            json!({ "source": "clear", "cwd": "/" }),
        ),
    );
    assert_eq!(sessions(&busy).len(), 2);
    assert_ne!(name(&busy, "new"), old_name);

    let two_idle = Sandbox::new();
    for id in ["one", "two"] {
        send(&two_idle, "codex", &prompt("codex", id, "/"));
        send(&two_idle, "codex", &stop("codex", id));
    }
    let names = [name(&two_idle, "one"), name(&two_idle, "two")];
    send(
        &two_idle,
        "codex",
        &event(
            "SessionStart",
            "three",
            json!({ "source": "clear", "cwd": "/" }),
        ),
    );
    assert_eq!(sessions(&two_idle).len(), 3);
    assert!(!names.contains(&name(&two_idle, "three")));

    let agy = Sandbox::new();
    send(
        &agy,
        "antigravity",
        &agy_event("PreInvocation", "old", "old"),
    );
    let old_agy = name(&agy, "old");
    send(
        &agy,
        "antigravity",
        &agy_event("PreInvocation", "new", "new"),
    );
    assert_ne!(name(&agy, "new"), old_agy);
}

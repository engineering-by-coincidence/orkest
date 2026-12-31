//! Behaviour tests for Herdr terminal labels, quota renewal, and worker terminals.

pub(crate) mod core;
mod effort;
mod labels;
mod more;

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Value, json};

use crate::harness::{agent, event, name, prompt, stop};
use crate::quota::{change_saved, claude, read as read_quota};
use crate::support::{Run, Sandbox};
use core::StandInCore;

const ID: &str = "23718343-d197-4a8d-963a-859400756821";

fn send_in(
    sandbox: &Sandbox,
    core: &StandInCore,
    terminal: &str,
    harness: &str,
    payload: &Value,
) -> Run {
    core.attach(sandbox.prepare(&["hook", harness]), terminal)
        .input(&payload.to_string())
        .run()
}

#[test]
fn labels_appear_at_a_prompt_and_unchanged_keys_are_never_sent_twice() {
    let sandbox = Sandbox::new();
    let core = StandInCore::start(&sandbox);
    core.add_own_terminal("t7", Path::new("/"));
    core.set_label("t7", "user.note", "stays");

    let first_prompt = event(
        "UserPromptSubmit",
        ID,
        json!({ "model": "claude-opus-4-7", "effort": { "level": "high" } }),
    );
    assert_eq!(
        send_in(&sandbox, &core, "t7", "claude-code", &first_prompt).code,
        Some(0)
    );
    let session_name = name(&sandbox, ID);
    assert_eq!(
        core.labels("t7"),
        BTreeMap::from([
            ("user.note".into(), "stays".into()),
            ("ork.session".into(), ID.into()),
            ("ork.name".into(), session_name),
            ("ork.harness".into(), "claude-code".into()),
            ("ork.model".into(), "claude-opus-4-7".into()),
            ("ork.effort".into(), "high".into()),
            ("ork.state".into(), "working".into()),
        ])
    );

    // Neither a no-op step nor an identical prompt sends terminal.label again.
    core.clear_calls();
    let noop_step = event(
        "PostToolUse",
        ID,
        json!({ "model": "claude-opus-4-7", "effort": { "level": "high" } }),
    );
    send_in(&sandbox, &core, "t7", "claude-code", &noop_step);
    assert_eq!(core.calls(), [] as [(String, Value); 0]);
    send_in(&sandbox, &core, "t7", "claude-code", &first_prompt);
    assert_eq!(
        core.label_patches(),
        [] as [(String, BTreeMap<String, String>); 0]
    );
}

fn patch(terminal: &str, key: &str, value: &str) -> Vec<(String, BTreeMap<String, String>)> {
    vec![(
        terminal.to_owned(),
        BTreeMap::from([(key.to_owned(), value.to_owned())]),
    )]
}

#[test]
fn question_sub_agents_idle_interrupted_and_end_update_only_what_changed() {
    let sandbox = Sandbox::new();
    let core = StandInCore::start(&sandbox);
    core.add_own_terminal("t7", Path::new("/"));
    core.set_label("t7", "user.note", "stays");

    send_in(
        &sandbox,
        &core,
        "t7",
        "claude-code",
        &prompt("claude-code", ID, "/"),
    );

    // PermissionRequest switches only ork.state to asking; PostToolUse switches back to working.
    core.clear_calls();
    send_in(
        &sandbox,
        &core,
        "t7",
        "claude-code",
        &event("PermissionRequest", ID, Value::Null),
    );
    assert_eq!(core.label_patches(), patch("t7", "ork.state", "asking"));
    core.clear_calls();
    send_in(
        &sandbox,
        &core,
        "t7",
        "claude-code",
        &event("PostToolUse", ID, Value::Null),
    );
    assert_eq!(core.label_patches(), patch("t7", "ork.state", "working"));

    // Sub-agents set ork.agents and remove it when done.
    core.clear_calls();
    send_in(
        &sandbox,
        &core,
        "t7",
        "claude-code",
        &event("SubagentStart", ID, json!({ "agent_id": "sub-1" })),
    );
    assert_eq!(core.label_patches(), patch("t7", "ork.agents", "1"));
    core.clear_calls();
    send_in(
        &sandbox,
        &core,
        "t7",
        "claude-code",
        &event("SubagentStop", ID, json!({ "agent_id": "sub-1" })),
    );
    assert_eq!(core.label_patches(), patch("t7", "ork.agents", ""));

    // Stop, Interrupt, and SessionEnd transition state and then clear all ork.* labels.
    core.clear_calls();
    send_in(
        &sandbox,
        &core,
        "t7",
        "claude-code",
        &stop("claude-code", ID),
    );
    assert_eq!(core.label_patches(), patch("t7", "ork.state", "idle"));
    send_in(
        &sandbox,
        &core,
        "t7",
        "claude-code",
        &event("Interrupt", ID, Value::Null),
    );
    assert_eq!(core.labels("t7").get("ork.state").unwrap(), "interrupted");

    send_in(
        &sandbox,
        &core,
        "t7",
        "claude-code",
        &event("SessionEnd", ID, Value::Null),
    );
    assert_eq!(
        core.labels("t7"),
        BTreeMap::from([("user.note".into(), "stays".into())])
    );
}

#[test]
fn focus_command_mcp_focus_tool_and_clear_keep_labels_in_sync() {
    let sandbox = Sandbox::new();
    let core = StandInCore::start(&sandbox);
    core.add_own_terminal("t3", Path::new("/"));

    send_in(
        &sandbox,
        &core,
        "t3",
        "claude-code",
        &event(
            "UserPromptSubmit",
            "old",
            json!({ "model": "claude-opus-4-7", "effort": { "level": "high" } }),
        ),
    );
    let kept_name = name(&sandbox, "old");

    // `ork focus` updates only ork.focus, and a subsequent prompt preserves it.
    core.clear_calls();
    let focus_cmd = core.attach(
        agent(
            &sandbox,
            "claude-code",
            "old",
            &["focus", "fixing", "parser"],
        ),
        "t3",
    );
    assert_eq!(focus_cmd.run().code, Some(0));
    assert_eq!(
        core.label_patches(),
        vec![(
            "t3".into(),
            BTreeMap::from([("ork.focus".into(), "fixing parser".into())])
        )]
    );
    send_in(
        &sandbox,
        &core,
        "t3",
        "claude-code",
        &prompt("claude-code", "old", "/"),
    );
    assert_eq!(core.labels("t3").get("ork.focus").unwrap(), "fixing parser");

    // The MCP server's `focus` tool updates ork.focus as well.
    let call = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "focus",
            "arguments": { "text": "via mcp tool" },
            "_meta": {},
        },
    });
    let mcp = core
        .attach(sandbox.prepare(&["mcp", "claude-code"]), "t3")
        .input(&format!("{call}\n"))
        .run();
    assert_eq!(mcp.code, Some(0));
    assert_eq!(core.labels("t3").get("ork.focus").unwrap(), "via mcp tool");

    // Across `/clear`, name, model and effort stay while session updates and focus clears.
    send_in(
        &sandbox,
        &core,
        "t3",
        "claude-code",
        &event("SessionEnd", "old", json!({ "reason": "clear" })),
    );
    send_in(
        &sandbox,
        &core,
        "t3",
        "claude-code",
        &event("SessionStart", "new", json!({ "source": "clear" })),
    );
    assert_eq!(core.labels("t3").get("ork.session").unwrap(), "new");
    assert_eq!(core.labels("t3").get("ork.name").unwrap(), &kept_name);
    assert_eq!(
        core.labels("t3").get("ork.model").unwrap(),
        "claude-opus-4-7"
    );
    assert_eq!(core.labels("t3").get("ork.effort").unwrap(), "high");
    assert_eq!(core.labels("t3").get("ork.state").unwrap(), "idle");
    assert!(!core.labels("t3").contains_key("ork.focus"));
}

#[test]
fn codex_shared_server_labels_one_window_and_refuses_ambiguous_twins() {
    let sandbox = Sandbox::new();
    let (dir, _) = sandbox.repository();
    let core = StandInCore::start(&sandbox);
    // Neither terminal has own_session_id(), matching Codex's detached app-server daemon.
    core.add_terminal("t1", Some(11), &dir, Some("codex"));
    core.add_terminal("t2", Some(12), &dir, Some("codex"));

    // Two free Codex terminals in the same directory: neither is labeled.
    let first = event(
        "UserPromptSubmit",
        "cx-1",
        json!({ "cwd": dir, "model": "gpt-5.4" }),
    );
    send_in(&sandbox, &core, "t1", "codex", &first);
    assert_eq!(core.labels("t1"), BTreeMap::new());
    assert_eq!(core.labels("t2"), BTreeMap::new());

    // With one window in `dir`, it gets the labels, and later events find it by ork.session.
    let solo = Sandbox::new();
    let solo_core = StandInCore::start(&solo);
    solo_core.add_terminal("t1", Some(11), &dir, Some("codex"));
    send_in(&solo, &solo_core, "t1", "codex", &first);
    assert_eq!(solo_core.labels("t1").get("ork.session").unwrap(), "cx-1");
    send_in(
        &solo,
        &solo_core,
        "t1",
        "codex",
        &event("Stop", "cx-1", json!({ "cwd": dir })),
    );
    assert_eq!(solo_core.labels("t1").get("ork.state").unwrap(), "idle");

    // Once t1 carries open session cx-1, a second window opened in `dir` is unambiguous for cx-2.
    solo_core.add_terminal("t2", Some(12), &dir, Some("codex"));
    let second = event(
        "UserPromptSubmit",
        "cx-2",
        json!({ "cwd": dir, "model": "gpt-5.4" }),
    );
    send_in(&solo, &solo_core, "t1", "codex", &second);
    assert_eq!(solo_core.labels("t1").get("ork.session").unwrap(), "cx-1");
    assert_eq!(solo_core.labels("t2").get("ork.session").unwrap(), "cx-2");
}

#[test]
fn remote_quota_recovery_returns_only_the_open_sessions_current_model_windows() {
    let sandbox = Sandbox::new();
    let core = StandInCore::start(&sandbox);
    core.add_own_terminal("t1", Path::new("/"));
    claude(
        &sandbox,
        "Current session: 40% used\nCurrent week (Fable): 5% used",
    );
    read_quota(&sandbox, &[]);
    let begins = event(
        "UserPromptSubmit",
        ID,
        json!({ "model": "claude-opus-4-7" }),
    );
    send_in(&sandbox, &core, "t1", "claude-code", &begins);
    let mut expected: Value = serde_json::from_str(&core.labels("t1")["ork.quota"]).unwrap();
    assert_eq!(expected["windows"].as_array().unwrap().len(), 1);
    expected["windows"][0]["left"] = json!(25.0);
    change_saved(&sandbox, |saved| {
        saved[0]["usage"]["pools"][0]["windows"][0]["left"] = json!(25.0);
    });
    let read = |harness: &str, id: &str| {
        let result = sandbox.ork(&["quota", "--label", "--harness", harness, "--session", id]);
        assert_eq!(result.code, Some(0), "{}", result.stderr);
        serde_json::from_str::<Value>(&result.stdout).unwrap()
    };
    assert_eq!(read("claude-code", ID), expected);
    assert_eq!(read("codex", ID), Value::Null);
    assert_eq!(read("claude-code", "missing"), Value::Null);
    assert_eq!(sandbox.ork(&["quota", "--label"]).code, Some(2));
}

#[test]
fn a_reading_that_something_else_asked_for_reaches_every_session_of_the_account() {
    let sandbox = Sandbox::new();
    let core = StandInCore::start(&sandbox);
    for address in ["t1", "t2", "t3"] {
        core.add_own_terminal(address, Path::new("/"));
    }
    claude(
        &sandbox,
        "Current session: 40% used\nCurrent week (Fable): 5% used",
    );
    read_quota(&sandbox, &[]);
    for (terminal, id, model) in [
        ("t1", "works", "claude-opus-4-7"),
        ("t2", "rests", "claude-fable-5"),
    ] {
        let begins = event("UserPromptSubmit", id, json!({ "model": model }));
        send_in(&sandbox, &core, terminal, "claude-code", &begins);
    }
    send_in(
        &sandbox,
        &core,
        "t2",
        "claude-code",
        &stop("claude-code", "rests"),
    );
    send_in(
        &sandbox,
        &core,
        "t3",
        "codex",
        &prompt("codex", "other", "/"),
    );

    // A widget keeps the reading fresh, so no session ever has a reason to ask for one itself.
    change_saved(&sandbox, |saved| {
        saved[0]["usage"]["pools"][0]["windows"][0]["left"] = json!(25.0);
        saved[0]["read"] = json!(saved[0]["read"].as_u64().unwrap() + 1);
    });
    let step = event("PostToolUse", "works", Value::Null);
    core.clear_calls();
    send_in(&sandbox, &core, "t1", "claude-code", &step);

    let patches = core.label_patches();
    assert_eq!(patches.len(), 2, "{patches:?}");
    for (terminal, labels) in &patches {
        assert!(terminal != "t3" && labels.len() == 1, "{patches:?}");
        assert!(
            labels["ork.quota"].contains(r#""left":25.0"#),
            "{patches:?}"
        );
        assert_eq!(labels["ork.quota"].contains("Fable"), terminal == "t2");
    }

    // The same reading is not sent again, and Herdr is not even asked.
    core.clear_calls();
    send_in(&sandbox, &core, "t1", "claude-code", &step);
    assert_eq!(core.calls(), [] as [(String, Value); 0]);
}

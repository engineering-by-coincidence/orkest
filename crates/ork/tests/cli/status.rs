//! ork status, with sessions that harnesses report through ork hook.

mod fields;
mod more;

use std::fs::{self, File};
use std::os::unix::fs::symlink;
use std::path::Path;

use serde_json::{Value, json};

use crate::harness::{
    agent, agy_event, command, event, name, prompt, send, session, sessions, stop,
};
use crate::support::Sandbox;

const ID: &str = "23718343-d197-4a8d-963a-859400756821";

#[test]
fn a_session_is_listed_from_its_first_event_to_its_last() {
    let sandbox = Sandbox::new();
    assert_eq!(sessions(&sandbox), [] as [Value; 0]);
    assert!(!sandbox.ork_home().exists());

    let start = json!({ "source": "startup", "model": "claude-haiku-5-5" });
    send(&sandbox, "claude-code", &event("SessionStart", ID, start));
    let idle = session(&sandbox);
    assert_eq!(idle["id"], ID);
    assert_eq!(idle["harness"], "claude-code");
    assert_eq!(idle["home"], Value::Null);
    assert_eq!(idle["model"], "claude-haiku-5-5");
    assert_eq!(idle["state"], "idle");
    assert_eq!(idle["process"], std::process::id());

    let prompt = event("UserPromptSubmit", ID, json!({ "prompt": "go" }));
    // Its first prompt tells its agent what ork is for, once.
    let first = send(&sandbox, "claude-code", &prompt).unwrap();
    assert!(first.contains("`ork gate -- <command>`"), "{first}");
    assert_eq!(send(&sandbox, "claude-code", &prompt), None);
    let working = session(&sandbox);
    assert_eq!(working["state"], "working");
    // This event does not name the model.
    for field in ["name", "model"] {
        assert_eq!(working[field], idle[field]);
    }

    let end = event("SessionEnd", ID, json!({ "reason": "other" }));
    send(&sandbox, "claude-code", &end);
    assert_eq!(sessions(&sandbox), [] as [Value; 0]);
    // A session that ork has never seen can end too.
    send(&sandbox, "claude-code", &end);
}

#[test]
fn every_harness_says_in_its_own_way_what_its_session_does() {
    let task = |kind: &str, status: &str| {
        let tasks = json!([{ "id": "1", "type": kind, "status": status }]);
        event("Stop", ID, json!({ "background_tasks": tasks }))
    };
    let plain = |name: &str| event(name, ID, Value::Null);
    let prompt = || plain("UserPromptSubmit");
    let compact = event("SessionStart", ID, json!({ "source": "compact" }));
    let sub_agent = event("Stop", ID, json!({ "agent_id": "a1" }));
    let call = || agy_event("PreInvocation", ID, ID);
    let ends = |reason: &str| {
        let mut stop = agy_event("Stop", ID, ID);
        stop["terminationReason"] = json!(reason);
        stop
    };
    for (harness, events, expected) in [
        ("claude-code", vec![prompt(), plain("Stop")], "idle"),
        ("claude-code", vec![prompt(), plain("StopFailure")], "idle"),
        (
            "claude-code",
            vec![prompt(), plain("Interrupt")],
            "interrupted",
        ),
        (
            "claude-code",
            vec![prompt(), task("shell", "running")],
            "idle",
        ),
        (
            "claude-code",
            vec![prompt(), task("subagent", "completed")],
            "idle",
        ),
        (
            "claude-code",
            vec![prompt(), task("subagent", "running")],
            "working",
        ),
        ("claude-code", vec![prompt(), sub_agent], "working"),
        ("claude-code", vec![prompt(), compact], "working"),
        ("codex", vec![prompt()], "working"),
        ("codex", vec![prompt(), plain("Stop")], "idle"),
        ("codex", vec![prompt(), plain("Interrupt")], "interrupted"),
        ("antigravity", vec![call()], "working"),
        ("antigravity", vec![call(), ends("ERROR")], "idle"),
        (
            "antigravity",
            vec![call(), ends("USER_CANCELED")],
            "interrupted",
        ),
        (
            "antigravity",
            vec![call(), agy_event("Stop", ID, ID)],
            "idle",
        ),
        (
            "antigravity",
            vec![call(), agy_event("Stop", ID, "sub-agent")],
            "working",
        ),
    ] {
        let sandbox = Sandbox::new();
        for event in &events {
            send(&sandbox, harness, event);
        }
        assert_eq!(
            session(&sandbox)["state"],
            expected,
            "{harness}: {events:?}"
        );
    }
}

/// What the text says that the only session does.
fn activity(sandbox: &Sandbox) -> String {
    let text = sandbox.ork(&["status"]).stdout;
    let column = text.split("  ").nth(1).expect("there is a second column");
    let column = column.split(" (").next().unwrap_or(column);
    let (activity, _age) = column.rsplit_once(' ').expect("it says since when");
    activity.to_owned()
}

#[test]
fn a_question_to_the_user_shows_until_its_agent_goes_on() {
    const ASKING: &str = "asking its user";
    // What a sub-agent does has its id in front.
    for (harness, events, expected) in [
        ("claude-code", "PermissionRequest", ASKING),
        ("claude-code", "PermissionRequest PostToolUse", "working"),
        (
            "claude-code",
            "PermissionRequest PostToolUseFailure",
            "working",
        ),
        (
            "claude-code",
            "PermissionRequest UserPromptSubmit",
            "working",
        ),
        ("claude-code", "PermissionRequest Interrupt", "interrupted"),
        ("claude-code", "PermissionRequest Stop", "idle"),
        ("claude-code", "a1/PermissionRequest PostToolUse", ASKING),
        (
            "claude-code",
            "a1/PermissionRequest UserPromptSubmit",
            ASKING,
        ),
        ("claude-code", "a1/PermissionRequest a2/PostToolUse", ASKING),
        (
            "claude-code",
            "a1/PermissionRequest a1/PostToolUse",
            "working",
        ),
        (
            "claude-code",
            "a1/PermissionRequest a1/SubagentStop",
            "working",
        ),
        ("claude-code", "a1/PermissionRequest Stop", "idle"),
        ("codex", "PermissionRequest", ASKING),
        ("codex", "PermissionRequest PostToolUse", "working"),
        ("codex", "a1/PermissionRequest", "working"),
    ] {
        let sandbox = Sandbox::new();
        send(&sandbox, harness, &prompt(harness, ID, "/"));
        for name in events.split(' ') {
            let (agent, name) = match name.split_once('/') {
                Some((agent, name)) => (json!({ "agent_id": agent }), name),
                None => (Value::Null, name),
            };
            send(&sandbox, harness, &event(name, ID, agent));
        }
        assert_eq!(activity(&sandbox), expected, "{harness}: {events}");
    }
}

#[test]
fn a_tool_that_asks_the_user_counts_where_no_event_says_so() {
    for (harness, tool) in [
        ("codex", "request_user_input"),
        ("antigravity", "ask_question"),
    ] {
        let sandbox = Sandbox::new();
        send(&sandbox, harness, &prompt(harness, ID, "/"));
        let mut call = command(harness, ID, "");
        if harness == "codex" {
            call["tool_name"] = json!(tool);
        } else {
            call["toolCall"]["name"] = json!(tool);
        }
        send(&sandbox, harness, &call);
        assert_eq!(activity(&sandbox), "asking its user");
        let session = session(&sandbox);
        assert!(session["asking"][ID].is_u64(), "{session}");
        // In Antigravity this comes before the next step.
        send(&sandbox, harness, &prompt(harness, ID, "/"));
        assert_eq!(activity(&sandbox), "working");
    }
}

#[test]
fn an_agent_that_another_hook_keeps_going_is_at_work() {
    for harness in ["claude-code", "codex"] {
        let sandbox = Sandbox::new();
        let after = |event: &Value| {
            send(&sandbox, harness, event);
            activity(&sandbox)
        };
        let step = event("PostToolUse", ID, Value::Null);
        let mut by_sub_agent = command(harness, ID, "ls");
        by_sub_agent["agent_id"] = json!("a1");
        after(&prompt(harness, ID, "/"));
        assert_eq!(after(&stop(harness, ID)), "idle");
        assert_eq!(after(&by_sub_agent), "idle");
        assert_eq!(after(&command(harness, ID, "ls")), "working");
        assert_eq!(after(&stop(harness, ID)), "idle");
        assert_eq!(after(&step), "working");
        after(&event("Interrupt", ID, Value::Null));
        assert_eq!(after(&step), "interrupted");
    }
}

#[test]
fn a_second_window_does_not_take_a_session_off_the_list() {
    let sandbox = Sandbox::new();
    send(&sandbox, "claude-code", &prompt("claude-code", ID, "/"));
    let focus = ["focus", "fixing the parser"];
    assert_eq!(
        agent(&sandbox, "claude-code", ID, &focus).run().code,
        Some(0)
    );
    let before = session(&sandbox);
    let ork = env!("CARGO_BIN_EXE_ork");
    // The second window is a shell here, which calls the hook and ends.
    let elsewhere = |name: &str| {
        let window = sandbox.program("/bin/sh", &["-c", "\"$0\" hook claude-code; exit", ork]);
        let event = event(name, ID, json!({ "source": "resume" }));
        assert_eq!(window.input(&event.to_string()).run().code, Some(0));
    };
    elsewhere("SessionStart");
    elsewhere("SessionEnd");
    assert_eq!(session(&sandbox), before);
    let end = event("SessionEnd", ID, Value::Null);
    send(&sandbox, "claude-code", &end);
    assert_eq!(sessions(&sandbox), [] as [Value; 0]);
}

#[test]
fn a_session_that_was_killed_is_gone() {
    let sandbox = Sandbox::new();
    let prompt = event("UserPromptSubmit", ID, Value::Null);
    let ork = env!("CARGO_BIN_EXE_ork");
    // This shell calls the hook and ends without another word.
    let harness = sandbox.program("/bin/sh", &["-c", "\"$0\" hook codex; exit", ork]);
    assert_eq!(harness.input(&prompt.to_string()).run().code, Some(0));
    let files = || {
        fs::read_dir(sandbox.ork_home().join("sessions"))
            .unwrap()
            .count()
    };
    assert_eq!(files(), 1);
    assert_eq!(sessions(&sandbox), [] as [Value; 0]);

    // The next one that starts clears away what it left.
    send(
        &sandbox,
        "codex",
        &event("UserPromptSubmit", "other", Value::Null),
    );
    assert_eq!(session(&sandbox)["id"], "other");
    assert_eq!(files(), 1);
}

#[test]
fn an_antigravity_session_is_open_as_long_as_its_lock_is_held() {
    let sandbox = Sandbox::new();
    let locks = sandbox.user_home().join(".gemini/antigravity-cli/presence");
    fs::create_dir_all(&locks).unwrap();
    let lock = File::create(locks.join(format!("{ID}.lock"))).unwrap();
    lock.lock().unwrap();
    // Nobody holds the lock of the second one, so its process decides.
    File::create(locks.join("second.lock")).unwrap();
    for id in [ID, "second"] {
        send(&sandbox, "antigravity", &agy_event("PreInvocation", id, id));
    }
    assert_eq!(sessions(&sandbox).len(), 2);
    drop(lock);
    assert_eq!(session(&sandbox)["id"], "second");
}

#[test]
fn a_session_that_was_silent_for_a_week_is_dropped() {
    let sandbox = Sandbox::new();
    let prompt = event("UserPromptSubmit", ID, Value::Null);
    send(&sandbox, "codex", &prompt);
    let since = session(&sandbox)["since"].as_u64().unwrap();
    let file = fs::read_dir(sandbox.ork_home().join("sessions")).unwrap();
    let file = file.last().unwrap().unwrap().path();
    let text = fs::read_to_string(&file).unwrap();
    let days_ago = |days: u64| {
        let then = since - days * 24 * 60 * 60;
        fs::write(&file, text.replace(&since.to_string(), &then.to_string())).unwrap();
        sessions(&sandbox).len()
    };
    assert_eq!((days_ago(6), days_ago(8)), (1, 0));
    send(&sandbox, "codex", &prompt);
    assert_eq!(sessions(&sandbox).len(), 1);
}

#[test]
fn a_count_that_makes_no_sense_does_not_stop_the_hook() {
    let sandbox = Sandbox::new();
    send(
        &sandbox,
        "codex",
        &event("UserPromptSubmit", ID, Value::Null),
    );
    let file = fs::read_dir(sandbox.ork_home().join("sessions")).unwrap();
    let file = file.last().unwrap().unwrap().path();
    let mut record: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    record["stops"] = u32::MAX.into();
    fs::write(&file, record.to_string()).unwrap();
    send(&sandbox, "codex", &event("Stop", ID, Value::Null));
    assert_eq!(session(&sandbox)["state"], "idle");
}

#[test]
fn a_session_has_the_same_name_when_it_is_resumed() {
    let sandbox = Sandbox::new();
    let named = |id: &str| {
        let start = event("UserPromptSubmit", id, Value::Null);
        send(&sandbox, "claude-code", &start);
        let name = session(&sandbox)["name"].clone();
        send(
            &sandbox,
            "claude-code",
            &event("SessionEnd", id, Value::Null),
        );
        name
    };
    assert_eq!(named(ID), named(ID));
    assert_ne!(named(ID), named("23718343-d197-4a8d-963a-859400756822"));
}

#[test]
fn worktrees_of_a_repository_are_one_project() {
    let sandbox = Sandbox::new();
    let (main, second) = sandbox.repository();
    for (id, directory) in [
        ("a", main.join("src")),
        ("b", second.clone()),
        ("c", main.clone()),
    ] {
        let place = json!({ "cwd": directory });
        send(&sandbox, "codex", &event("UserPromptSubmit", id, place));
    }
    let sessions = sessions(&sandbox);
    let worktree = |id: &str| {
        let session = sessions.iter().find(|session| session["id"] == id).unwrap();
        assert_eq!(session["project"], json!(main.join(".git")));
        assert!(session["name"].as_str().unwrap().contains("-website-"));
        session["worktree"].clone()
    };
    assert_eq!(worktree("a"), json!(main));
    assert_eq!(worktree("b"), json!(second));
    assert_eq!(worktree("c"), json!(main));

    let copied_b = main.join("copied-b");
    fs::create_dir_all(&copied_b).unwrap();
    fs::copy(second.join(".git"), copied_b.join(".git")).unwrap();
    send(
        &sandbox,
        "codex",
        &event("UserPromptSubmit", "d", json!({ "cwd": copied_b })),
    );
    let all = crate::harness::sessions(&sandbox);
    let nested = all.iter().find(|s| s["id"] == "d").unwrap();
    assert_eq!(
        (&nested["project"], &nested["worktree"]),
        (&json!(copied_b), &json!(copied_b))
    );
}

#[test]
fn a_session_that_moves_keeps_its_name() {
    let sandbox = Sandbox::new();
    let (main, second) = sandbox.repository();
    let work_in = |directory: &Path| {
        let place = json!({ "cwd": directory });
        send(&sandbox, "claude-code", &event("Stop", ID, place));
        session(&sandbox)
    };
    let (before, after) = (work_in(sandbox.path("bin").as_path()), work_in(&second));
    assert_eq!(after["name"], before["name"]);
    assert_eq!(after["project"], json!(main.join(".git")));
}

#[test]
fn a_link_to_a_worktree_leads_to_the_same_one() {
    let sandbox = Sandbox::new();
    let (main, _) = sandbox.repository();
    let link = sandbox.path("link");
    symlink(&main, &link).unwrap();
    let start = |id: &str, directory: &Path| {
        let directory = directory.to_str().unwrap();
        send(&sandbox, "codex", &prompt("codex", id, directory))
    };
    let first = start("first", &main).unwrap();
    assert!(!first.contains("Other agent sessions"), "{first}");
    let text = start("second", &link.join("src")).unwrap();
    assert!(text.contains(&name(&sandbox, "first")), "{text}");
    for session in sessions(&sandbox) {
        assert_eq!(session["worktree"], json!(main), "{session}");
    }
}

#[test]
fn the_text_shows_the_same_in_columns() {
    let sandbox = Sandbox::new();
    let start = event("SessionStart", ID, json!({ "model": "claude-haiku-5-5" }));
    let start_in = |home: &str| {
        let hook = sandbox.prepare(&["hook", "claude-code"]);
        let hook = hook.env("CLAUDE_CONFIG_DIR", sandbox.user_home().join(home));
        assert_eq!(hook.input(&start.to_string()).run().code, Some(0));
        let text = sandbox.ork(&["status"]).stdout;
        let (row, gate) = text.split_once('\n').expect("there are two lines");
        assert_eq!(gate, "gate: free\n");
        row.split("  ").map(str::to_owned).collect::<Vec<_>>()
    };
    let row = start_in(".claude-work");
    assert_eq!(row[0], session(&sandbox)["name"]);
    assert!(
        row[1].starts_with("idle ") && row[1].ends_with('s'),
        "{row:?}"
    );
    assert_eq!(
        row[2..],
        ["claude-code (.claude-work)", "claude-haiku-5-5", "/"]
    );
    // The usual home needs no mention, not even when the variable names it.
    assert_eq!(start_in(".claude")[2], "claude-code");
}

#[test]
fn a_machine_without_sessions_says_so() {
    let run = Sandbox::new().ork(&["status"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout, "no open sessions\ngate: free\n");
}

#[test]
fn a_store_that_cannot_be_used_is_reported() {
    let sandbox = Sandbox::new();
    let file = sandbox.path("file");
    fs::write(&file, "").unwrap();
    let prompt = event("UserPromptSubmit", ID, Value::Null).to_string();
    let hook = sandbox.prepare(&["hook", "codex"]).env("ORK_HOME", &file);
    let hook = hook.input(&prompt).run();
    let status = sandbox.prepare(&["status"]).env("ORK_HOME", &file).run();
    for (run, problem) in [(hook, "record the session"), (status, "look up the state")] {
        assert_eq!((run.code, run.stdout.as_str()), (Some(1), ""));
        let start = format!("error: could not {problem}: {}/sessions", file.display());
        assert!(run.stderr.starts_with(&start), "{}", run.stderr);
    }
}

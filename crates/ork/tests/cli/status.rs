//! ork status, with sessions that harnesses report through ork hook.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::support::Sandbox;

const ID: &str = "23718343-d197-4a8d-963a-859400756821";

/// An event of Claude Code or Codex. The other fields come on top.
fn event(name: &str, id: &str, other: Value) -> Value {
    let mut event = json!({ "hook_event_name": name, "session_id": id, "cwd": "/" });
    let fields = event.as_object_mut().expect("the event is an object");
    if let Value::Object(other) = other {
        fields.extend(other);
    }
    event
}

/// An event of Antigravity, from a conversation that the first of the two ids belongs to.
fn agy_event(name: &str, root: &str, id: &str) -> Value {
    json!({
        "hookEventName": name,
        "conversationId": id,
        "rootConversationId": root,
        "cwd": "/",
        "modelName": "gemini-4-hydrogen-low",
    })
}

/// Reports an event. The test itself is the harness that calls the hook, so it is still there after.
fn send(sandbox: &Sandbox, harness: &str, event: &Value) {
    let hook = sandbox.prepare(&["hook", harness]);
    let run = hook.input(&event.to_string()).run();
    let result = (run.code, run.stdout.as_str(), run.stderr.as_str());
    assert_eq!(result, (Some(0), "", ""), "{event}");
}

fn sessions(sandbox: &Sandbox) -> Vec<Value> {
    let run = sandbox.ork(&["status", "--json"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let mut report: Value = serde_json::from_str(&run.stdout).expect("the report is JSON");
    match report.get_mut("sessions").map(Value::take) {
        Some(Value::Array(sessions)) => sessions,
        other => panic!("not a list: {other:?}"),
    }
}

fn session(sandbox: &Sandbox) -> Value {
    let mut sessions = sessions(sandbox);
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    sessions.remove(0)
}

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
    send(&sandbox, "claude-code", &prompt);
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
    for (harness, events, expected) in [
        ("claude-code", vec![prompt(), plain("Stop")], "idle"),
        ("claude-code", vec![prompt(), plain("StopFailure")], "idle"),
        ("claude-code", vec![prompt(), plain("Interrupt")], "idle"),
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
        ("codex", vec![prompt(), plain("Interrupt")], "idle"),
        ("antigravity", vec![call()], "working"),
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

/// A repository with a second worktree, as git lays them out.
fn repository(sandbox: &Sandbox) -> (PathBuf, PathBuf) {
    let (main, second) = (sandbox.path("website"), sandbox.path("fix"));
    let own = main.join(".git/worktrees/fix");
    for directory in [&own, &main.join("src"), &second] {
        fs::create_dir_all(directory).expect("the directory can be created");
    }
    let link = format!("gitdir: {}\n", own.display());
    fs::write(second.join(".git"), link).expect("the link can be written");
    fs::write(own.join("commondir"), "../..\n").expect("the file can be written");
    let real = |path: &Path| fs::canonicalize(path).expect("the directory exists");
    (real(&main), real(&second))
}

#[test]
fn worktrees_of_a_repository_are_one_project() {
    let sandbox = Sandbox::new();
    let (main, second) = repository(&sandbox);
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
}

#[test]
fn a_session_that_moves_keeps_its_name() {
    let sandbox = Sandbox::new();
    let (main, second) = repository(&sandbox);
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

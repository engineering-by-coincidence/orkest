//! Kiro CLI interactive sessions (`kiro-cli chat`): presence, gate, `/clear`, `/quit`, `Esc`, and
//! waking through `ork mail wait`.

mod engine;
mod setup;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

use serde_json::{Value, json};

use self::engine::{Engine, kiro_event, write_lease, write_session_meta, write_turn_marker};
use crate::files::Repo;
use crate::harness::{agent, name, prompt, send, session, sessions};
use crate::support::{Sandbox, wait_until};

const ID: &str = "sess_01";

fn kiro_agent(sandbox: &Sandbox, sid: &str, args: &[&str]) -> crate::support::Invocation {
    sandbox.prepare(args).env("KIRO_SESSION_ID", sid)
}

#[test]
fn first_prompt_delivers_plain_text_guide_worktree_files_wait_reminder_and_session_meta() {
    let repo = Repo::new();
    fs::write(repo.main.join(".env"), "SECRET=1\n").unwrap();
    let kiro_home = repo.sandbox.path("kiro-home");
    write_session_meta(&kiro_home, ID, "qwen3-coder-next", Some("high"));
    let mut engine = Engine::start(&repo.sandbox, &kiro_home, ID);

    let out = engine.hook(&kiro_event(
        "UserPromptSubmit",
        ID,
        &repo.linked,
        json!({ "prompt": "hello" }),
    ));
    assert!(
        serde_json::from_str::<Value>(&out).is_err(),
        "must be plain text: {out}"
    );
    let listed = session(&repo.sandbox);
    let own_name = listed["name"].as_str().unwrap();
    assert_eq!(listed["harness"], "kiro");
    assert_eq!(listed["process"], engine.pid);
    assert_eq!(listed["model"], "qwen3-coder-next");
    assert_eq!(listed["effort"], "high");
    assert_eq!(listed["state"], "working");
    assert!(repo.linked.join(".env").is_file());
    for expected in [
        "Copied from the main checkout: .env.",
        &format!("This session is called {own_name}."),
        "separate worktree",
        "`ork gate -- <command>`",
        "`ork mail wait --for 2592000`",
    ] {
        assert!(out.contains(expected), "missing {expected:?} in:\n{out}");
    }

    // Switching model to one without effort is picked up at Stop.
    write_session_meta(&kiro_home, ID, "qwen3-coder-next", None);
    assert_eq!(
        engine.hook(&kiro_event("Stop", ID, &repo.linked, Value::Null)),
        ""
    );
    let stopped = session(&repo.sandbox);
    assert_eq!(stopped["state"], "idle");
    assert_eq!(stopped["effort"], Value::Null);
}

#[test]
fn a_level_that_no_event_tells_of_shows_in_status_at_once_and_on_file_at_any_event() {
    let sandbox = Sandbox::new();
    let kiro_home = sandbox.path("kiro-home");
    write_session_meta(&kiro_home, ID, "claude-haiku-5.5", Some("high"));
    let mut engine = Engine::start(&sandbox, &kiro_home, ID);
    let root = Path::new("/");
    engine.hook(&kiro_event("UserPromptSubmit", ID, root, Value::Null));
    assert_eq!(session(&sandbox)["effort"], "high");

    write_session_meta(&kiro_home, ID, "claude-haiku-5.5", Some("low"));
    let status = sandbox.prepare(&["status", "--json"]);
    let status = status.env("KIRO_HOME", &kiro_home).run().stdout;
    let listed = &serde_json::from_str::<Value>(&status).unwrap()["sessions"][0];
    assert_eq!(listed["effort"], "high");
    assert_eq!(listed["chosen_effort"], "low");

    let step = json!({ "tool_name": "fs_read" });
    engine.hook(&kiro_event("PostToolUse", ID, root, step));
    assert_eq!(session(&sandbox)["effort"], "low");
}

#[test]
fn clear_inherits_name_and_unread_mail_while_quit_and_shutdown_end_the_session() {
    let sandbox = Sandbox::new();
    let root = Path::new("/");
    send(&sandbox, "codex", &prompt("codex", "peer", "/bin"));
    let kiro_home = sandbox.path("kiro-home");
    let mut engine = Engine::start(&sandbox, &kiro_home, "sess_a");

    engine.hook(&kiro_event("UserPromptSubmit", "sess_a", root, Value::Null));
    let kept_name = name(&sandbox, "sess_a");
    agent(
        &sandbox,
        "codex",
        "peer",
        &["mail", "send", &kept_name, "before clear"],
    )
    .run();

    // /clear sends SessionEnd with reason "other", and the engine stays alive.
    engine.hook(&kiro_event(
        "SessionEnd",
        "sess_a",
        root,
        json!({ "reason": "other" }),
    ));
    agent(
        &sandbox,
        "codex",
        "peer",
        &["mail", "send", &kept_name, "during clear"],
    )
    .run();

    engine.set_session("sess_b");
    let next_out = engine.hook(&kiro_event("UserPromptSubmit", "sess_b", root, Value::Null));
    assert_eq!(name(&sandbox, "sess_b"), kept_name);
    assert!(next_out.contains("> before clear\n"), "{next_out}");
    assert!(next_out.contains("> during clear\n"), "{next_out}");

    // /quit also sends SessionEnd with reason "other", and then its engine exits.
    engine.hook(&kiro_event(
        "SessionEnd",
        "sess_b",
        root,
        json!({ "reason": "other" }),
    ));
    drop(engine);
    let remaining = sessions(&sandbox);
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0]["id"], "peer");

    // Any other SessionEnd reason ends the session at once even while its engine lives.
    let mut engine2 = Engine::start(&sandbox, &kiro_home, "sess_c");
    engine2.hook(&kiro_event("UserPromptSubmit", "sess_c", root, Value::Null));
    assert_eq!(sessions(&sandbox).len(), 2);
    engine2.hook(&kiro_event(
        "SessionEnd",
        "sess_c",
        root,
        json!({ "reason": "shutdown" }),
    ));
    assert_eq!(sessions(&sandbox).len(), 1);
}

#[test]
fn sub_agent_question_post_tool_mail_and_stop_never_blocks() {
    let sandbox = Sandbox::new();
    let root = Path::new("/");
    send(&sandbox, "codex", &prompt("codex", "peer", "/bin"));
    let kiro_home = sandbox.path("kiro-home");
    let mut engine = Engine::start(&sandbox, &kiro_home, ID);
    engine.hook(&kiro_event("UserPromptSubmit", ID, root, Value::Null));
    let to = name(&sandbox, ID);

    // Sub-agent sends tool events with its own session_id while KIRO_SESSION_ID is ID.
    let sub_tool = json!({ "tool_name": "execute_bash", "tool_input": { "command": "ls" } });
    engine.hook(&kiro_event("PreToolUse", "sess_sub", root, sub_tool));
    let kiro_only = || {
        sessions(&sandbox)
            .into_iter()
            .find(|s| s["harness"] == "kiro")
            .unwrap()
    };
    assert_eq!(kiro_only()["agents"].as_array().unwrap().len(), 1);
    assert_eq!(kiro_only()["agents"][0]["id"], "sess_sub");
    engine.hook(&kiro_event("Stop", "sess_sub", root, Value::Null));
    assert_eq!(kiro_only()["agents"].as_array().unwrap().len(), 0);

    // PermissionRequest marks the session as asking its user until PostToolUse.
    engine.hook(&kiro_event("PermissionRequest", ID, root, Value::Null));
    assert!(sandbox.ork(&["status"]).stdout.contains("asking its user"));
    agent(&sandbox, "codex", "peer", &["mail", "send", &to, "on way"]).run();

    let own_tool = json!({ "tool_name": "execute_bash", "tool_input": { "command": "ls" } });
    let post = engine.hook(&kiro_event("PostToolUse", ID, root, own_tool));
    assert!(!sandbox.ork(&["status"]).stdout.contains("asking its user"));
    let parsed: Value = serde_json::from_str(&post).unwrap();
    assert_eq!(parsed["hookSpecificOutput"]["hookEventName"], "PostToolUse");
    let ctx = parsed["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(ctx.contains("> on way\n"), "{ctx}");
    assert!(ctx.contains("`ork mail wait --for 2592000`"), "{ctx}");

    // A command that its user allowed in the background says nothing before it ends. The next one does.
    engine.hook(&kiro_event("PermissionRequest", ID, root, Value::Null));
    assert!(sandbox.ork(&["status"]).stdout.contains("asking its user"));
    let next = json!({ "tool_name": "execute_bash", "tool_input": { "command": "ls" } });
    assert_eq!(engine.hook(&kiro_event("PreToolUse", ID, root, next)), "");
    assert!(!sandbox.ork(&["status"]).stdout.contains("asking its user"));

    // Stop never blocks, even when mail arrives right before Stop.
    agent(&sandbox, "codex", "peer", &["mail", "send", &to, "at stop"]).run();
    assert_eq!(engine.hook(&kiro_event("Stop", ID, root, Value::Null)), "");
    assert_eq!(kiro_only()["state"], "idle");
}

#[test]
fn escape_marks_working_session_interrupted_and_prevents_waking() {
    let sandbox = Sandbox::new();
    let root = Path::new("/");
    send(&sandbox, "codex", &prompt("codex", "peer", "/bin"));
    let kiro_home = sandbox.path("kiro-home");
    let mut engine = Engine::start(&sandbox, &kiro_home, ID);
    let marker = write_turn_marker(&sandbox);

    engine.hook(&kiro_event("UserPromptSubmit", ID, root, Value::Null));
    let kiro_state = || {
        sessions(&sandbox)
            .into_iter()
            .find(|s| s["harness"] == "kiro")
            .unwrap()["state"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(kiro_state(), "working");

    // Start background mail wait, verify a second one exits immediately, and prompt omits reminder.
    let waiter = kiro_agent(&sandbox, ID, &["mail", "wait", "--for", "2"]).start();
    wait_until("wait lock held", || {
        engine
            .hook(&kiro_event("UserPromptSubmit", ID, root, Value::Null))
            .is_empty()
    });
    let second = kiro_agent(&sandbox, ID, &["mail", "wait", "--for", "5"]).run();
    assert_eq!(second.code, Some(0));
    assert!(
        second.stdout.contains("already running"),
        "{}",
        second.stdout
    );

    // When the directory cannot be read (as in a sandbox), only the events count.
    let markers_dir = marker.parent().unwrap();
    fs::set_permissions(markers_dir, fs::Permissions::from_mode(0o000)).unwrap();
    assert_eq!(kiro_state(), "working");
    fs::set_permissions(markers_dir, fs::Permissions::from_mode(0o700)).unwrap();

    // Esc removes the turn marker without sending Stop.
    fs::remove_file(&marker).unwrap();
    assert_eq!(kiro_state(), "interrupted");

    let to = name(&sandbox, ID);
    let sent = agent(
        &sandbox,
        "codex",
        "peer",
        &["mail", "send", &to, "do not wake"],
    )
    .run();
    assert!(
        sent.stdout.contains("its user has interrupted it"),
        "{}",
        sent.stdout
    );
    sleep(Duration::from_millis(250));
    let read_json = kiro_agent(&sandbox, ID, &["mail", "read", "--json"]).run();
    let unread: Value = serde_json::from_str(&read_json.stdout).unwrap();
    assert_eq!(unread["messages"].as_array().unwrap().len(), 1);
    assert_eq!(waiter.finish().stdout, "no mail\n");
}

#[test]
fn waking_through_mail_wait_and_reason_when_none_runs() {
    let sandbox = Sandbox::new();
    let root = Path::new("/");
    send(&sandbox, "codex", &prompt("codex", "peer", "/bin"));
    let kiro_home = sandbox.path("kiro-home");
    let mut engine = Engine::start(&sandbox, &kiro_home, ID);
    engine.hook(&kiro_event("UserPromptSubmit", ID, root, Value::Null));
    engine.hook(&kiro_event("Stop", ID, root, Value::Null));
    let to = name(&sandbox, ID);

    // Without ork mail wait running, the sender hears why at once.
    let no_wait = agent(&sandbox, "codex", "peer", &["mail", "send", &to, "asleep"]).run();
    assert_eq!(
        no_wait.stdout,
        format!(
            "{to} reads this with its next prompt at the latest: it has no `ork mail wait` running\n"
        )
    );
    let delivered = engine.hook(&kiro_event("UserPromptSubmit", ID, root, Value::Null));
    assert!(delivered.contains("> asleep\n"), "{delivered}");

    // A job that waits does not end while the session works: a hook may hand the mail over first.
    let waiter = kiro_agent(&sandbox, ID, &["mail", "wait", "--for", "9"]).start();
    wait_until("the job to wait", || {
        engine
            .hook(&kiro_event("UserPromptSubmit", ID, root, Value::Null))
            .is_empty()
    });
    agent(&sandbox, "codex", "peer", &["mail", "send", &to, "on way"]).run();
    sleep(Duration::from_millis(700));
    let tool = json!({ "tool_name": "execute_bash", "tool_input": { "command": "ls" } });
    let on_way = engine.hook(&kiro_event("PostToolUse", ID, root, tool));
    assert!(on_way.contains("> on way"), "{on_way}");
    assert!(
        !on_way.contains("mail wait"),
        "the job still runs: {on_way}"
    );
    engine.hook(&kiro_event("Stop", ID, root, Value::Null));

    let sending = agent(&sandbox, "codex", "peer", &["mail", "send", &to, "wake up"]).start();
    let wait_out = waiter.finish();
    assert_eq!(wait_out.code, Some(0));
    assert_eq!(
        wait_out.stdout,
        "there is mail, and it comes with the next prompt\n"
    );
    assert!(!wait_out.stdout.contains("wake up"));

    // Kiro fires PostToolUse for the finished background job before UserPromptSubmit.
    let job_done =
        json!({ "tool_name": "execute_bash", "tool_input": { "command": "ork mail wait" } });
    assert_eq!(
        engine.hook(&kiro_event("PostToolUse", ID, root, job_done)),
        ""
    );
    let woken = engine.hook(&kiro_event("UserPromptSubmit", ID, root, Value::Null));
    assert!(woken.contains("> wake up\n"), "{woken}");
    assert!(woken.contains("`ork mail wait --for 2592000`"), "{woken}");
    assert_eq!(
        sending.finish().stdout,
        format!("{to} was idle, and is reading this now\n")
    );
}

#[test]
fn a_run_without_a_window_is_no_session_but_keeps_to_the_gate() {
    let sandbox = Sandbox::new();
    let root = Path::new("/");
    let kiro_home = sandbox.path("kiro-home");
    let mut engine = Engine::start(&sandbox, &kiro_home, ID);
    write_lease(&kiro_home, ID, "Kiro CLI (non-interactive)");
    for (event, extra) in [
        ("UserPromptSubmit", json!({ "prompt": "hello" })),
        ("PostToolUse", json!({ "tool_name": "execute_bash" })),
        ("Stop", Value::Null),
        ("SessionEnd", json!({ "reason": "client_disconnect" })),
    ] {
        assert_eq!(
            engine.hook(&kiro_event(event, ID, root, extra)),
            "",
            "{event}"
        );
        assert_eq!(sessions(&sandbox), Vec::<Value>::new(), "{event}");
    }
    let heavy = json!({ "tool_name": "execute_bash", "tool_input": { "command": "cargo test" } });
    let refused = engine.hook(&kiro_event("PreToolUse", ID, root, heavy));
    assert!(refused.contains("ork gate -- cargo test"), "{refused}");
}

#[test]
fn refusal_and_broken_events_or_wrong_arguments_always_exit_zero() {
    let sandbox = Sandbox::new();
    let heavy = kiro_event(
        "PreToolUse",
        ID,
        Path::new("/"),
        json!({ "tool_name": "execute_bash", "tool_input": { "command": "cargo test" } }),
    );
    for is_worker in [false, true] {
        let mut inv = sandbox
            .prepare(&["hook", "kiro"])
            .env("KIRO_SESSION_ID", ID)
            .input(&heavy.to_string());
        if is_worker {
            inv = inv.env("ORK_RUN", "1");
        }
        let run = inv.run();
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        let answer: Value = serde_json::from_str(&run.stdout).unwrap();
        assert_eq!(answer["hookSpecificOutput"]["permissionDecision"], "deny");
        let reason = answer["hookSpecificOutput"]["permissionDecisionReason"]
            .as_str()
            .unwrap();
        assert!(reason.contains("`ork gate -- cargo test`"), "{reason}");
    }

    let blocked_home = sandbox.path("not-a-dir");
    fs::write(&blocked_home, "").unwrap();
    let kiro_home = sandbox.path("kiro-home");
    write_lease(&kiro_home, ID, "kiro-cli");
    let broken_store = sandbox
        .prepare(&["hook", "kiro"])
        .env("ORK_HOME", &blocked_home)
        .env("KIRO_HOME", &kiro_home)
        .env("KIRO_SESSION_ID", ID)
        .input(&kiro_event("UserPromptSubmit", ID, Path::new("/"), Value::Null).to_string())
        .run();
    assert_eq!(broken_store.code, Some(0));
    assert_eq!(broken_store.stdout, "");
    assert!(
        broken_store.stderr.starts_with("error: "),
        "{}",
        broken_store.stderr
    );

    for (args, input) in [
        (&["hook", "kiro"][..], "not json"),
        (&["hook", "kiro"], ""),
        (&["hook", "kiro", "extra"], "{}"),
        (&["--unknown", "hook", "kiro"], "{}"),
    ] {
        let run = sandbox.prepare(args).input(input).run();
        assert_eq!(run.code, Some(0), "{args:?}: {}", run.stderr);
        assert_eq!(run.stdout, "", "{args:?}");
        assert!(
            run.stderr.starts_with("error: "),
            "{args:?}: {}",
            run.stderr
        );
    }
}

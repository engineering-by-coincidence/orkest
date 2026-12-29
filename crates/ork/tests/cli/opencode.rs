//! `OpenCode` sessions, with a window process and a shared server process.

mod disabled;
mod setup;

use std::fs;
use std::io::{BufRead, BufReader, ErrorKind};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::harness::{agent, name, prompt, send, session, sessions};
use crate::support::{Conversation, Run, Sandbox};

const ID: &str = "ses_01";

/// A long-lived process standing for an `OpenCode` window or shared server, calling `ork hook opencode`
/// as its child so `ork` sees its process id as `parent`.
struct Side {
    process: Conversation,
    out: PathBuf,
    pid: u32,
}

impl Side {
    fn start(sandbox: &Sandbox, socket: Option<&Path>) -> Self {
        let ork = env!("CARGO_BIN_EXE_ork");
        let n = rand_suffix();
        let (inp, out) = (
            sandbox.path(&format!("in-{n}")),
            sandbox.path(&format!("out-{n}")),
        );
        let script = format!(
            "echo $$\nwhile IFS= read -r line; do\n  \
               printf '%s' \"$line\" > '{}'\n  \
               '{ork}' hook opencode < '{}' > '{}'\n  \
               echo done\n\
             done",
            inp.display(),
            inp.display(),
            out.display(),
        );
        let runner = sandbox.script(&format!("side-{n}"), &script);
        let path = runner.to_str().expect("the script path is UTF-8");
        let mut inv = sandbox.program(path, &[]);
        if let Some(socket) = socket {
            inv = inv
                .env("ORK_OPENCODE_SOCKET", socket)
                .env("OPENCODE_SESSION_ID", ID);
        }
        let process = inv.converse();
        let pid: u32 = process
            .hear()
            .trim()
            .parse()
            .expect("the side prints its pid");
        Self { process, out, pid }
    }

    fn hook(&mut self, event: &Value) -> Option<Value> {
        self.process.say(event.to_string());
        let _ = self.process.hear();
        let text = fs::read_to_string(&self.out).unwrap_or_default();
        (!text.trim().is_empty()).then(|| serde_json::from_str(&text).expect("hook output is JSON"))
    }
}

fn rand_suffix() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNT: AtomicU32 = AtomicU32::new(0);
    COUNT.fetch_add(1, Ordering::Relaxed)
}

fn side_event(side: &str, hook_name: &str, id: &str, extra: Value) -> Value {
    let mut base = json!({
        "side": side,
        "hook_event_name": hook_name,
        "session_id": id,
        "cwd": "/",
    });
    if let Value::Object(extra) = extra {
        base.as_object_mut()
            .expect("the event is an object")
            .extend(extra);
    }
    base
}

fn window_event(hook_name: &str, id: &str, extra: Value) -> Value {
    side_event("window", hook_name, id, extra)
}

fn server_event(hook_name: &str, id: &str, extra: Value) -> Value {
    side_event("server", hook_name, id, extra)
}

fn hook_direct(sandbox: &Sandbox, event: &Value) -> Run {
    sandbox
        .prepare(&["hook", "opencode"])
        .input(&event.to_string())
        .run()
}

fn check_first_prompt_guide(first: &Value) {
    let guide = first
        .pointer("/hookSpecificOutput/additionalContext")
        .and_then(Value::as_str)
        .expect("the first prompt includes agent instructions");
    assert!(guide.contains("`ork gate -- <command>`"), "{guide}");
    assert!(guide.contains("separate worktree"), "{guide}");
    assert!(guide.contains("`ork focus '...'`"), "{guide}");
}

#[test]
fn presence_tracks_the_window_process_while_the_server_drives_turns() {
    let sandbox = Sandbox::new();
    let mut win = Side::start(&sandbox, None);
    let mut srv = Side::start(&sandbox, None);
    assert_ne!(win.pid, srv.pid);

    let opened_out = win.hook(&window_event(
        "SessionStart",
        ID,
        json!({ "source": "startup" }),
    ));
    assert_eq!(opened_out, None);
    let opened = session(&sandbox);
    assert_eq!(opened["harness"], "opencode");
    assert_eq!(opened["state"], "idle");
    assert_eq!(opened["process"], win.pid);

    let first = srv
        .hook(&server_event("UserPromptSubmit", ID, Value::Null))
        .unwrap();
    check_first_prompt_guide(&first);
    assert_eq!(session(&sandbox)["state"], "working");
    assert_eq!(session(&sandbox)["process"], win.pid);

    let step = json!({ "model": "openrouter/qwen-coder", "effort": { "level": "high" } });
    srv.hook(&server_event("PostToolUse", ID, step));
    assert_eq!(session(&sandbox)["model"], "openrouter/qwen-coder");
    assert_eq!(session(&sandbox)["effort"], "high");

    srv.hook(&server_event("Interrupt", ID, Value::Null));
    assert_eq!(session(&sandbox)["state"], "interrupted");
    srv.hook(&server_event("StopFailure", ID, Value::Null));
    assert_eq!(session(&sandbox)["state"], "idle");
    srv.hook(&server_event("Stop", ID, Value::Null));
    assert_eq!(session(&sandbox)["process"], win.pid);
}

#[test]
fn server_reports_sub_agents_questions_compaction_and_focus_for_open_window() {
    let sandbox = Sandbox::new();
    let mut win = Side::start(&sandbox, None);
    let mut srv = Side::start(&sandbox, None);
    win.hook(&window_event(
        "SessionStart",
        ID,
        json!({ "source": "startup" }),
    ));
    srv.hook(&server_event("UserPromptSubmit", ID, Value::Null));

    let sub = json!({ "agent_id": "ses_sub", "agent_type": "general" });
    srv.hook(&server_event("SubagentStart", ID, sub.clone()));
    assert_eq!(session(&sandbox)["agents"].as_array().unwrap().len(), 1);
    let focused = sandbox
        .prepare(&["focus", "checking presence"])
        .env("OPENCODE", "1")
        .env("OPENCODE_SESSION_ID", ID)
        .run();
    assert_eq!(focused.code, Some(0), "{}", focused.stderr);
    assert_eq!(session(&sandbox)["focus"], "checking presence");

    srv.hook(&server_event("PermissionRequest", ID, Value::Null));
    assert!(sandbox.ork(&["status"]).stdout.contains("asking its user"));
    srv.hook(&server_event("PostToolUse", ID, Value::Null));
    assert!(!sandbox.ork(&["status"]).stdout.contains("asking its user"));

    // Its turn ends while the sub-agent goes on, which also outlasts the next prompt.
    let running = json!([{ "id": "ses_sub", "type": "subagent", "status": "running" }]);
    let stopped = json!({ "background_tasks": running });
    srv.hook(&server_event("Stop", ID, stopped));
    assert_eq!(session(&sandbox)["state"], "working");
    srv.hook(&server_event("UserPromptSubmit", ID, Value::Null));
    assert_eq!(session(&sandbox)["agents"].as_array().unwrap().len(), 1);
    srv.hook(&server_event("SubagentStop", ID, sub));
    srv.hook(&server_event("Stop", ID, json!({ "background_tasks": [] })));
    assert_eq!(session(&sandbox)["state"], "idle");

    let compact = srv
        .hook(&server_event(
            "SessionStart",
            ID,
            json!({ "source": "compact" }),
        ))
        .unwrap();
    let text = compact["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(text.contains("`ork run`"), "{text}");
}

#[test]
fn first_prompt_waits_briefly_when_the_window_reports_late() {
    let sandbox = Sandbox::new();
    let mut win = Side::start(&sandbox, None);

    // Server hook starts first; window reports SessionStart 60ms later.
    let prompt_ev = server_event("UserPromptSubmit", ID, Value::Null).to_string();
    let server_hook = sandbox
        .prepare(&["hook", "opencode"])
        .input(&prompt_ev)
        .start();
    sleep(Duration::from_millis(60));
    win.hook(&window_event(
        "SessionStart",
        ID,
        json!({ "source": "startup" }),
    ));

    let finished = server_hook.finish();
    assert_eq!((finished.code, finished.stderr.as_str()), (Some(0), ""));
    let answer: Value = serde_json::from_str(&finished.stdout).unwrap();
    let guide = answer["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(guide.contains("`ork focus '...'`"), "{guide}");
    assert_eq!(session(&sandbox)["process"], win.pid);
    assert_eq!(session(&sandbox)["state"], "working");
}

#[test]
fn a_session_without_a_window_never_appears_in_status() {
    let sandbox = Sandbox::new();
    let bash = json!({ "tool_name": "Bash", "tool_input": { "command": "ls" } });
    for ev in [
        server_event(
            "UserPromptSubmit",
            "headless",
            json!({ "wait_for_window": false }),
        ),
        server_event("PreToolUse", "headless", bash),
        server_event("PostToolUse", "headless", json!({ "model": "lab/m" })),
        server_event("SessionStart", "headless", json!({ "source": "compact" })),
        server_event("Stop", "headless", Value::Null),
    ] {
        let run = hook_direct(&sandbox, &ev);
        assert_eq!((run.code, run.stdout.as_str()), (Some(0), ""), "{ev}");
    }
    assert_eq!(sessions(&sandbox), [] as [Value; 0]);
}

#[test]
fn new_session_after_clear_inherits_name_and_unread_mail_while_switch_does_not() {
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", "peer", "/"));
    let mut win = Side::start(&sandbox, None);
    let mut srv = Side::start(&sandbox, None);

    win.hook(&window_event(
        "SessionStart",
        "ses_a",
        json!({ "source": "startup" }),
    ));
    srv.hook(&server_event("UserPromptSubmit", "ses_a", Value::Null));
    let original_name = name(&sandbox, "ses_a");

    agent(
        &sandbox,
        "codex",
        "peer",
        &["mail", "send", &original_name, "before new"],
    )
    .run();
    win.hook(&window_event(
        "SessionEnd",
        "ses_a",
        json!({ "reason": "clear" }),
    ));
    agent(
        &sandbox,
        "codex",
        "peer",
        &["mail", "send", &original_name, "on home screen"],
    )
    .run();
    win.hook(&window_event(
        "SessionStart",
        "ses_b",
        json!({ "source": "clear" }),
    ));

    assert_eq!(name(&sandbox, "ses_b"), original_name);
    let answer = srv
        .hook(&server_event("UserPromptSubmit", "ses_b", Value::Null))
        .unwrap();
    let delivered = answer["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(delivered.contains("> before new\n"), "{delivered}");
    assert!(delivered.contains("> on home screen\n"), "{delivered}");

    // Plain switch to an existing session gives it its own name instead of taking over.
    win.hook(&window_event(
        "SessionEnd",
        "ses_b",
        json!({ "reason": "clear" }),
    ));
    win.hook(&window_event(
        "SessionStart",
        "ses_existing",
        json!({ "source": "startup" }),
    ));
    assert_ne!(name(&sandbox, "ses_existing"), original_name);
}

#[test]
fn two_windows_keep_separate_sessions_and_do_not_drop_a_shared_session_early() {
    let sandbox = Sandbox::new();
    let mut win1 = Side::start(&sandbox, None);
    let mut win2 = Side::start(&sandbox, None);

    win1.hook(&window_event(
        "SessionStart",
        "ses_1",
        json!({ "source": "startup" }),
    ));
    win2.hook(&window_event(
        "SessionStart",
        "ses_2",
        json!({ "source": "startup" }),
    ));
    assert_eq!(sessions(&sandbox).len(), 2);

    // Window 2 switches to ses_1 (already owned by Window 1) and then closes: ses_1 stays open!
    win2.hook(&window_event(
        "SessionEnd",
        "ses_2",
        json!({ "reason": "other" }),
    ));
    win2.hook(&window_event(
        "SessionStart",
        "ses_1",
        json!({ "source": "startup" }),
    ));
    win2.hook(&window_event(
        "SessionEnd",
        "ses_1",
        json!({ "reason": "other" }),
    ));
    drop(win2);

    let only = session(&sandbox);
    assert_eq!(only["id"], "ses_1");
    assert_eq!(only["process"], win1.pid);
}

#[test]
fn session_is_gone_after_exit_or_kill_even_when_the_shared_server_finishes_later() {
    let sandbox = Sandbox::new();
    let mut win1 = Side::start(&sandbox, None);
    let mut srv = Side::start(&sandbox, None);

    win1.hook(&window_event(
        "SessionStart",
        "ses_exit",
        json!({ "source": "startup" }),
    ));
    win1.hook(&window_event(
        "SessionEnd",
        "ses_exit",
        json!({ "reason": "other" }),
    ));
    assert_eq!(sessions(&sandbox), [] as [Value; 0]);

    // Killed window: drop `win2` without SessionEnd, then let the shared server emit Stop.
    let mut win2 = Side::start(&sandbox, None);
    win2.hook(&window_event(
        "SessionStart",
        "ses_killed",
        json!({ "source": "startup" }),
    ));
    srv.hook(&server_event("UserPromptSubmit", "ses_killed", Value::Null));
    assert_eq!(session(&sandbox)["id"], "ses_killed");
    drop(win2);

    assert_eq!(sessions(&sandbox), [] as [Value; 0]);
    srv.hook(&server_event("Stop", "ses_killed", Value::Null));
    assert_eq!(sessions(&sandbox), [] as [Value; 0]);
}

#[test]
fn mail_wakes_an_idle_opencode_window_through_its_socket() {
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", "sender", "/bin"));
    let socket = sandbox.path("oc.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let mut win = Side::start(&sandbox, Some(&socket));
    let mut srv = Side::start(&sandbox, None);

    win.hook(&window_event(
        "SessionStart",
        ID,
        json!({ "source": "startup" }),
    ));
    srv.hook(&server_event("UserPromptSubmit", ID, Value::Null));
    srv.hook(&server_event("Stop", ID, Value::Null));

    let to = name(&sandbox, ID);
    let sending = agent(
        &sandbox,
        "codex",
        "sender",
        &["mail", "send", &to, "wake up"],
    )
    .start();

    let deadline = Instant::now() + Duration::from_secs(5);
    listener.set_nonblocking(true).unwrap();
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(err) if err.kind() == ErrorKind::WouldBlock => {}
            Err(err) => panic!("{err}"),
        }
        assert!(
            Instant::now() < deadline,
            "nobody connected to ORK_OPENCODE_SOCKET"
        );
        sleep(Duration::from_millis(5));
    };
    stream.set_nonblocking(false).unwrap();
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    let payload: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(payload["type"], "user");
    let notice = payload["message"]["content"].as_str().unwrap();
    assert!(notice.contains("`ork mail read`"), "{notice}");

    let woken = srv
        .hook(&server_event("UserPromptSubmit", ID, Value::Null))
        .unwrap();
    let text = woken["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(text.contains("\n> wake up\n"), "{text}");
    let receipt = sending.finish().stdout;
    assert_eq!(receipt, format!("{to} was idle, and is reading this now\n"));
}

#[test]
fn gate_refuses_heavy_commands_in_windows_headless_runs_and_workers() {
    let sandbox = Sandbox::new();
    let heavy = server_event(
        "PreToolUse",
        "headless",
        json!({ "tool_name": "Bash", "tool_input": { "command": "cargo test" } }),
    );
    for is_worker in [false, true] {
        let mut inv = sandbox
            .prepare(&["hook", "opencode"])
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
    assert_eq!(sessions(&sandbox), [] as [Value; 0]);
}

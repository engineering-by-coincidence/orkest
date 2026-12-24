//! Shared absolute hook deadlines across sender notices, wakes, Herdr, and saturated sockets.

use std::fs::{self, File};
use std::time::{Duration, Instant};

use rustix::net::{AddressFamily, SocketAddrUnix, SocketType, bind, listen, socket};
use serde_json::Value;

use super::{FROM, TO, two};
use crate::harness::{agent, agy_event, command, event, name, prompt, send, stop};
use crate::support::Sandbox;

#[test]
fn all_hook_side_work_shares_one_deadline_and_leaves_remaining_work_queued() {
    let sandbox = Sandbox::new();
    for id in ["hook-owner", "sender-1", "sender-2", "wake-peer"] {
        send(&sandbox, "codex", &prompt("codex", id, "/bin"));
        if id != "hook-owner" {
            send(&sandbox, "codex", &stop("codex", id));
        }
    }
    // Queue an untold wake for `wake-peer` while no `codex` binary is on PATH yet.
    let peer_name = name(&sandbox, "wake-peer");
    let queued = agent(
        &sandbox,
        "codex",
        "hook-owner",
        &["mail", "send", &peer_name, "hi"],
    )
    .run();
    assert!(
        queued.stdout.contains("Hooks try again"),
        "{}",
        queued.stdout
    );

    // Open an Antigravity recipient, send direct mail from both idle senders, then drop its lock.
    let locks = sandbox.user_home().join(".gemini/antigravity-cli/presence");
    fs::create_dir_all(&locks).unwrap();
    let lock = File::create(locks.join("dead-agy.lock")).unwrap();
    lock.lock().unwrap();
    send(
        &sandbox,
        "antigravity",
        &agy_event("PreInvocation", "dead-agy", "dead-agy"),
    );
    let agy_name = name(&sandbox, "dead-agy");
    for sender in ["sender-1", "sender-2"] {
        agent(
            &sandbox,
            "codex",
            sender,
            &["mail", "send", &agy_name, "unread"],
        )
        .run();
    }
    drop(lock);

    // Also attach a bound, never-accepted Herdr socket AND a slow `codex` wake (0.6s per call).
    let herdr_sock = sandbox.path("wedged-herdr.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&herdr_sock).unwrap();
    let calls = sandbox.path("wake-calls");
    sandbox.script(
        "bin/codex",
        &format!("echo \"$3\" >> '{}'\n/bin/sleep 0.6", calls.display()),
    );

    // Without one shared deadline: 2 sender wakes + 1 untold wake + Herdr would take > 2.1s.
    // With one shared 500 ms deadline, the hook finishes well under 1.3s and leaves the rest queued.
    let started = Instant::now();
    let run = sandbox
        .prepare(&["hook", "codex"])
        .env("HC_TERMINAL_ID", "t1")
        .env("HC_TERMINAL_SOCKET", &herdr_sock)
        .input(&command("codex", "hook-owner", "ls").to_string())
        .run();
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        started.elapsed() < Duration::from_millis(1300),
        "hook exceeded shared budget: {:?}",
        started.elapsed()
    );

    // Replace `codex` with a fast wake: the next hook drains every remaining queued wake.
    let fast_calls = sandbox.path("fast-calls");
    sandbox.script(
        "bin/codex",
        &format!("echo \"$3\" >> '{}'", fast_calls.display()),
    );
    send(&sandbox, "codex", &command("codex", "hook-owner", "ls"));
    let drained = fs::read_to_string(&fast_calls).unwrap_or_default();
    for expected in ["sender-2", "wake-peer"] {
        assert!(
            drained.lines().any(|line| line == expected)
                || fs::read_to_string(&calls)
                    .unwrap_or_default()
                    .lines()
                    .any(|line| line == expected),
            "missing wake for {expected}; slow={:?} fast={drained:?}",
            fs::read_to_string(&calls)
        );
    }
}

#[test]
fn unix_socket_connect_with_a_saturated_backlog_stops_at_the_deadline() {
    let sandbox = two("claude-code");
    let sock_path = sandbox.path("saturated.sock");
    let listener_fd = socket(AddressFamily::UNIX, SocketType::STREAM, None).unwrap();
    bind(&listener_fd, &SocketAddrUnix::new(&sock_path).unwrap()).unwrap();
    listen(&listener_fd, 1).unwrap();

    // Fill the listener's backlog queue with nonblocking clients without ever calling `accept`.
    let mut fillers = Vec::new();
    for _ in 0..32 {
        let Ok(client) =
            ork_home::connect_until(&sock_path, Instant::now() + Duration::from_millis(20))
        else {
            break;
        };
        fillers.push(client);
    }

    // Direct helper check: an already-expired or short deadline returns promptly without hanging.
    let started = Instant::now();
    let expired = ork_home::connect_until(&sock_path, Instant::now());
    assert!(expired.is_err());
    assert!(started.elapsed() < Duration::from_millis(50));

    // Hook check: both Claude Code socket wake and Herdr socket connect finish within budget.
    let hook = agent(&sandbox, "claude-code", TO, &["hook", "claude-code"])
        .env("CLAUDE_CODE_MESSAGING_SOCKET", &sock_path);
    hook.input(&stop("claude-code", TO).to_string()).run();
    agent(
        &sandbox,
        "codex",
        FROM,
        &["mail", "send", &name(&sandbox, TO), "wake"],
    )
    .run();

    let hook_started = Instant::now();
    let run = sandbox
        .prepare(&["hook", "codex"])
        .env("HC_TERMINAL_ID", "t1")
        .env("HC_TERMINAL_SOCKET", &sock_path)
        .input(&event("SessionEnd", FROM, Value::Null).to_string())
        .run();
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        hook_started.elapsed() < Duration::from_millis(1200),
        "saturated socket stalled hook for {:?}",
        hook_started.elapsed()
    );
    drop((fillers, listener_fd));
}

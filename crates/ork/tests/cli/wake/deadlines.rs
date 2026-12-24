//! Shared absolute hook deadlines across sender notices, wakes, Herdr, and saturated sockets.

use std::fs::{self, File};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use rustix::net::{AddressFamily, SocketAddrUnix, SocketType, bind, listen, socket};
use serde_json::{Value, json};

use super::{FROM, TO, two};
use crate::harness::{agent, agy_event, command, event, name, prompt, send, stop};
use crate::support::Sandbox;

fn mode_codex_script(mode: &Path, slow: &Path, fast: &Path) -> String {
    format!(
        "read -r step < '{}'\n\
         case \"$step\" in\n  \
           warmup) exit 0 ;;\n  \
           off) exit 1 ;;\n  \
           slow) echo \"$3\" >> '{}'; /bin/sleep 0.6 ;;\n  \
           fast) echo \"$3\" >> '{}' ;;\n\
         esac",
        mode.display(),
        slow.display(),
        fast.display(),
    )
}

#[test]
fn all_hook_side_work_shares_one_deadline_and_leaves_remaining_work_queued() {
    let sandbox = Sandbox::new();
    for id in ["hook-owner", "sender-1", "sender-2", "wake-peer"] {
        send(&sandbox, "codex", &prompt("codex", id, "/bin"));
        if id != "hook-owner" {
            send(&sandbox, "codex", &stop("codex", id));
        }
    }
    let (mode, calls, fast_calls) = (
        sandbox.path("codex-mode"),
        sandbox.path("wake-calls"),
        sandbox.path("fast-calls"),
    );
    fs::write(&mode, "warmup\n").unwrap();
    let stand_in = sandbox.script("bin/codex", &mode_codex_script(&mode, &calls, &fast_calls));
    let _ = Command::new(&stand_in).status().unwrap();
    fs::write(&mode, "off\n").unwrap();

    // Queue an untold wake for `wake-peer` while the stand-in refuses wakes.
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
    fs::write(&mode, "slow\n").unwrap();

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

    // Switch `codex` to a fast wake: the next hook drains every remaining queued wake.
    fs::write(&mode, "fast\n").unwrap();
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

#[test]
fn a_held_mailbox_lock_times_out_after_200ms_and_the_next_hook_finishes_it() {
    let sandbox = two("claude-code");
    agent(
        &sandbox,
        "codex",
        FROM,
        &["mail", "send", &name(&sandbox, TO), "behind held lock"],
    )
    .run();
    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", TO, json!({ "reason": "clear" })),
    );

    let old_key = ork_sessions::key("claude-code", TO);
    let old_record = sandbox
        .ork_home()
        .join("sessions")
        .join(format!("{old_key}.json"));
    let old_box = sandbox.ork_home().join("mail").join(&old_key);
    let held = File::open(&old_box).unwrap();
    held.lock().unwrap();

    let started = Instant::now();
    send(
        &sandbox,
        "claude-code",
        &event("SessionStart", "after-lock", json!({ "source": "clear" })),
    );
    assert!(
        started.elapsed() < Duration::from_millis(1200),
        "held mailbox lock stalled hook for {:?}",
        started.elapsed()
    );
    assert!(
        old_record.exists(),
        "old session record must stay while mailbox lock is held"
    );

    drop(held);
    let delivered = send(
        &sandbox,
        "claude-code",
        &prompt("claude-code", "after-lock", "/"),
    )
    .unwrap();
    assert!(delivered.contains("> behind held lock\n"), "{delivered}");
    assert!(
        !old_record.exists(),
        "next hook finishes handover once unlocked"
    );
}

#[cfg(test)]
fn seed_five_pending_transfers(
    sandbox: &Sandbox,
) -> (Vec<std::path::PathBuf>, Vec<std::path::PathBuf>, File) {
    let (mut dirs, mut old_records, mut box_locks) = (Vec::new(), Vec::new(), Vec::new());
    for idx in 0..5 {
        let dir = sandbox.path(&format!("wt-{idx}"));
        fs::create_dir_all(&dir).unwrap();
        let old_id = format!("old-{idx}");
        send(
            sandbox,
            "codex",
            &prompt("codex", &old_id, dir.to_str().unwrap()),
        );
        send(
            sandbox,
            "codex",
            &event("Stop", &old_id, json!({ "cwd": dir })),
        );
        let (recipient, msg) = (name(sandbox, &old_id), format!("transfer-{idx}"));
        let sent = agent(sandbox, "codex", FROM, &["mail", "send", &recipient, &msg]).run();
        assert!(sent.stdout.contains("Hooks try again"), "{}", sent.stdout);

        let old_key = ork_sessions::key("codex", &old_id);
        let record = sandbox
            .ork_home()
            .join("sessions")
            .join(format!("{old_key}.json"));
        old_records.push(record);
        let box_file = File::open(sandbox.ork_home().join("mail").join(&old_key)).unwrap();
        box_file.lock().unwrap();
        box_locks.push(box_file);
        dirs.push(dir);
    }
    let held_untold = File::open(sandbox.ork_home().join("mail/untold")).unwrap();
    held_untold.lock().unwrap();
    std::thread::scope(|scope| {
        for (idx, dir) in dirs.iter().enumerate() {
            scope.spawn(move || {
                let clear = json!({ "source": "clear", "cwd": dir });
                send(
                    sandbox,
                    "codex",
                    &event("SessionStart", &format!("new-{idx}"), clear),
                );
            });
        }
    });
    drop(box_locks);
    (dirs, old_records, held_untold)
}

#[test]
fn held_untold_lock_with_five_pending_transfers_respects_one_deadline_and_recovers() {
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", FROM, "/bin"));
    let (dirs, old_records, held_untold) = seed_five_pending_transfers(&sandbox);

    // With five transfers pending and `mail/untold` locked, one hook shares a single 500 ms budget
    // across every handover scan instead of waiting 200 ms per transfer on every scan.
    let started = Instant::now();
    send(&sandbox, "codex", &prompt("codex", "observer", "/bin"));
    assert!(
        started.elapsed() < Duration::from_millis(1300),
        "five pending transfers stalled hook for {:?}",
        started.elapsed()
    );
    assert!(
        old_records.iter().all(|record| record.exists()),
        "old records stay until untold wakes can be handed over"
    );

    drop(held_untold);
    let woken = sandbox.path("woken");
    let stand_in = sandbox.script(
        "bin/codex",
        &format!(
            "[ -n \"$3\" ] || exit 0\nprintf '%s\\n' \"$3\" >> '{}'",
            woken.display()
        ),
    );
    let _ = Command::new(&stand_in).status().unwrap();

    // The very next hook after the lock is released completes all five transfers and wakes all five.
    send(&sandbox, "codex", &command("codex", FROM, "ls"));
    for record in &old_records {
        assert!(
            !record.exists(),
            "leftover old record: {}",
            record.display()
        );
    }
    let woken_list = fs::read_to_string(&woken).unwrap_or_default();
    for (idx, dir) in dirs.iter().enumerate() {
        let new_id = format!("new-{idx}");
        assert!(
            woken_list.lines().any(|line| line == new_id),
            "missing wake for {new_id} in {woken_list:?}"
        );
        let text = send(
            &sandbox,
            "codex",
            &prompt("codex", &new_id, dir.to_str().unwrap()),
        )
        .unwrap();
        let expected = format!("> transfer-{idx}\n");
        assert!(text.contains(&expected), "missing {expected:?} in {text}");
    }
}

//! Tests for delayed Codex `/clear`, unique session names, and handover/retirement retry.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use serde_json::{Value, json};

use super::{FROM, TO, mail, two, unread};
use crate::harness::{agent, command, event, name, prompt, send, sessions, stop};
use crate::support::{Sandbox, wait_until};

#[test]
fn codex_clear_after_session_end_never_steals_a_live_neighbor() {
    let shared = Sandbox::new();
    send(&shared, "codex", &prompt("codex", "win-a", "/"));
    send(&shared, "codex", &prompt("codex", "win-b", "/"));
    send(&shared, "codex", &stop("codex", "win-b"));
    send(&shared, "codex", &prompt("codex", FROM, "/bin"));
    let (name_a, name_b) = (name(&shared, "win-a"), name(&shared, "win-b"));
    agent(
        &shared,
        "codex",
        FROM,
        &["mail", "send", &name_b, "for B alone"],
    )
    .run();

    send(&shared, "codex", &event("SessionEnd", "win-a", Value::Null));
    assert_eq!(sessions(&shared).len(), 2);
    let to_ended = agent(
        &shared,
        "codex",
        FROM,
        &["mail", "send", &name_a, "too late"],
    )
    .run();
    assert_eq!(to_ended.code, Some(1));

    send(
        &shared,
        "codex",
        &event(
            "SessionStart",
            "win-a-new",
            json!({ "source": "clear", "cwd": "/" }),
        ),
    );
    let name_a_new = name(&shared, "win-a-new");
    assert_ne!(name_a_new, name_a);
    assert_ne!(name_a_new, name_b);
    assert_eq!(name(&shared, "win-b"), name_b);
    let b_mail = send(&shared, "codex", &prompt("codex", "win-b", "/")).unwrap();
    assert!(b_mail.contains("> for B alone\n"), "{b_mail}");
    let a_welcome = send(&shared, "codex", &prompt("codex", "win-a-new", "/")).unwrap();
    assert!(!a_welcome.contains("for B alone"), "{a_welcome}");
}

#[test]
fn codex_clear_takes_over_a_unique_ended_session_once_and_expires_after_a_day() {
    let solo = Sandbox::new();
    let transcript = solo.path("transcript.jsonl");
    let turn = json!({ "type": "turn_context", "payload": { "effort": "high" } });
    fs::write(&transcript, format!("{turn}\n")).unwrap();
    send(
        &solo,
        "codex",
        &event(
            "UserPromptSubmit",
            "old",
            json!({ "cwd": "/", "model": "gpt-5.4", "transcript_path": transcript }),
        ),
    );
    send(&solo, "codex", &prompt("codex", FROM, "/bin"));
    send(
        &solo,
        "codex",
        &event("Stop", FROM, json!({ "cwd": "/bin" })),
    );
    let old_name = name(&solo, "old");
    solo.ork(&["mail", "send", "--to", &old_name, "waiting across end"]);
    send(&solo, "codex", &event("SessionEnd", "old", Value::Null));
    assert_eq!(sessions(&solo).len(), 1);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    assert_eq!(
        ork_sessions::Sessions::new(&solo.ork_home()).gone(now),
        [] as [(ork_sessions::Session, Option<u64>, bool); 0]
    );

    send(
        &solo,
        "codex",
        &event(
            "SessionStart",
            "new-1",
            json!({ "source": "clear", "cwd": "/" }),
        ),
    );
    assert_eq!(name(&solo, "new-1"), old_name);
    let new_record = sessions(&solo)
        .into_iter()
        .find(|it| it["id"] == "new-1")
        .unwrap();
    assert_eq!(new_record["effort"], "high");
    let delivered = send(&solo, "codex", &prompt("codex", "new-1", "/")).unwrap();
    assert!(delivered.contains("> waiting across end\n"), "{delivered}");

    // `new-1` is now working and `old` is marked taken over, so another `/clear` gets a fresh name.
    let clear = |id| event("SessionStart", id, json!({ "source": "clear", "cwd": "/" }));
    send(&solo, "codex", &clear("new-2"));
    assert_ne!(name(&solo, "new-2"), old_name);

    // An ended Codex session older than 24 hours is ignored on `/clear`.
    let stale = Sandbox::new();
    send(&stale, "codex", &prompt("codex", "aged", "/"));
    let aged_name = name(&stale, "aged");
    send(&stale, "codex", &event("SessionEnd", "aged", Value::Null));
    let ended_file = stale
        .ork_home()
        .join("sessions")
        .join(format!("{}.ended", ork_sessions::key("codex", "aged")));
    let raw = fs::read_to_string(&ended_file).unwrap();
    let ended_at: u64 = raw.split_whitespace().next().unwrap().parse().unwrap();
    fs::write(&ended_file, format!("{} done", ended_at - 86_401)).unwrap();
    send(&stale, "codex", &clear("after-day"));
    assert_ne!(name(&stale, "after-day"), aged_name);
}

#[test]
fn resumed_cleared_conversations_get_a_distinct_name_and_ambiguous_full_names_are_refused() {
    let sandbox = two("claude-code");
    let kept_name = name(&sandbox, TO);

    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", TO, json!({ "reason": "clear" })),
    );
    send(
        &sandbox,
        "claude-code",
        &event("SessionStart", "successor", json!({ "source": "clear" })),
    );
    assert_eq!(name(&sandbox, "successor"), kept_name);

    send(&sandbox, "claude-code", &prompt("claude-code", TO, "/"));
    let resumed_name = name(&sandbox, TO);
    assert_ne!(resumed_name, kept_name);
    assert_eq!(name(&sandbox, "successor"), kept_name);

    // Force duplicate full names on disk: delivery by full name is refused with both session ids.
    let to_file = sandbox
        .ork_home()
        .join("sessions")
        .join(format!("{}.json", ork_sessions::key("claude-code", TO)));
    let mut record: Value = serde_json::from_slice(&fs::read(&to_file).unwrap()).unwrap();
    record["name"] = json!(kept_name);
    fs::write(&to_file, record.to_string()).unwrap();

    for run in [
        agent(
            &sandbox,
            "codex",
            FROM,
            &["mail", "send", &kept_name, "ambiguous"],
        )
        .run(),
        sandbox.ork(&["mail", "send", "--to", &kept_name, "ambiguous"]),
    ] {
        assert_eq!(run.code, Some(1));
        assert!(
            run.stderr.contains("several open sessions"),
            "{}",
            run.stderr
        );
        assert!(run.stderr.contains(TO), "{}", run.stderr);
        assert!(run.stderr.contains("successor"), "{}", run.stderr);
    }
    assert_eq!(unread(&sandbox, "claude-code"), [] as [Value; 0]);

    assert_eq!(
        agent(
            &sandbox,
            "codex",
            FROM,
            &["mail", "send", "--to", TO, "by id"]
        )
        .run()
        .code,
        Some(0)
    );
    assert_eq!(unread(&sandbox, "claude-code").len(), 1);
    let succ_read = agent(&sandbox, "claude-code", "successor", &["mail", "read"]).run();
    assert_eq!(succ_read.stdout, "no mail\n");
}

#[test]
fn forwarding_follows_only_a_recorded_succession_relation_and_not_an_equal_name() {
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", FROM, "/"));
    send(
        &sandbox,
        "claude-code",
        &prompt("claude-code", "twin-a", "/"),
    );
    send(
        &sandbox,
        "claude-code",
        &prompt("claude-code", "twin-b", "/"),
    );
    let shared_name = name(&sandbox, "twin-a");

    let twin_b_file = sandbox.ork_home().join("sessions").join(format!(
        "{}.json",
        ork_sessions::key("claude-code", "twin-b")
    ));
    let mut record: Value = serde_json::from_slice(&fs::read(&twin_b_file).unwrap()).unwrap();
    record["name"] = json!(shared_name);
    fs::write(&twin_b_file, record.to_string()).unwrap();

    let early = (0..200)
        .map(|n| format!("early-{n}"))
        .find(|id| {
            send(&sandbox, "codex", &prompt("codex", id, "/"));
            if name(&sandbox, id) < shared_name {
                send(&sandbox, "codex", &stop("codex", id));
                true
            } else {
                send(&sandbox, "codex", &event("SessionEnd", id, Value::Null));
                false
            }
        })
        .unwrap();
    let (ready, go) = (sandbox.path("ready"), sandbox.path("go"));
    let ork = env!("CARGO_BIN_EXE_ork");
    let turn = prompt("codex", &early, "/");
    let stand_in = sandbox.script(
        "bin/codex",
        &format!(
            "if [ \"$3\" = '{early}' ]; then\n  \
               echo > '{}'\n  \
               until [ -e '{}' ]; do /bin/sleep 0.01; done\n  \
               echo '{turn}' | '{ork}' hook codex > /dev/null\n\
             fi",
            ready.display(),
            go.display(),
        ),
    );
    let _ = Command::new(&stand_in).status().unwrap();

    let broadcast = agent(
        &sandbox,
        "codex",
        FROM,
        &["mail", "send", "--json", "project", "broadcast check"],
    )
    .start();
    wait_until("early wake", || ready.exists());
    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", "twin-a", json!({ "reason": "other" })),
    );
    fs::write(&go, "").unwrap();

    let run = broadcast.finish();
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let twin_b_mail = send(
        &sandbox,
        "claude-code",
        &prompt("claude-code", "twin-b", "/"),
    )
    .unwrap();
    assert_eq!(
        twin_b_mail.matches("> broadcast check\n").count(),
        1,
        "{twin_b_mail}"
    );
}

#[test]
fn failed_handover_and_failed_ended_notices_keep_session_records_until_the_next_hook_finishes_them()
{
    let sandbox = two("claude-code");
    mail(&sandbox, &[&name(&sandbox, TO), "carry me over"]);
    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", TO, json!({ "reason": "clear" })),
    );

    let old_record = sandbox
        .ork_home()
        .join("sessions")
        .join(format!("{}.json", ork_sessions::key("claude-code", TO)));
    let new_box = sandbox
        .ork_home()
        .join("mail")
        .join(ork_sessions::key("claude-code", "after"));
    fs::create_dir_all(&new_box).unwrap();
    fs::write(new_box.join("keep"), "").unwrap();
    fs::set_permissions(&new_box, fs::Permissions::from_mode(0o500)).unwrap();

    send(
        &sandbox,
        "claude-code",
        &event("SessionStart", "after", json!({ "source": "clear" })),
    );
    assert!(
        old_record.exists(),
        "old session record must stay until mail moves"
    );

    fs::set_permissions(&new_box, fs::Permissions::from_mode(0o700)).unwrap();
    let got = send(
        &sandbox,
        "claude-code",
        &prompt("claude-code", "after", "/"),
    )
    .unwrap();
    assert!(got.contains("> carry me over\n"), "{got}");
    assert!(
        !old_record.exists(),
        "old session record goes once handover succeeds"
    );

    let ended_box = two("claude-code");
    mail(&ended_box, &[&name(&ended_box, TO), "never read"]);
    let ended_record = ended_box
        .ork_home()
        .join("sessions")
        .join(format!("{}.json", ork_sessions::key("claude-code", TO)));
    let sender_box = ended_box
        .ork_home()
        .join("mail")
        .join(ork_sessions::key("codex", FROM));
    fs::create_dir_all(&sender_box).unwrap();
    fs::write(sender_box.join("keep"), "").unwrap();
    fs::set_permissions(&sender_box, fs::Permissions::from_mode(0o500)).unwrap();

    send(
        &ended_box,
        "claude-code",
        &event("SessionEnd", TO, json!({ "reason": "other" })),
    );
    assert!(
        ended_record.exists(),
        "ended session record must stay until notice is stored"
    );

    fs::set_permissions(&sender_box, fs::Permissions::from_mode(0o700)).unwrap();
    let notice = send(&ended_box, "codex", &command("codex", FROM, "ls")).unwrap();
    assert!(notice.contains(" ended at "), "{notice}");
    assert!(notice.contains("\"never read\""), "{notice}");
    assert!(
        !ended_record.exists(),
        "ended session record goes once notice is stored"
    );
}

#[test]
fn chained_pending_handovers_follow_the_chain_to_its_end_up_to_eight_steps() {
    let sandbox = two("claude-code");
    mail(&sandbox, &[&name(&sandbox, TO), "skip middle mailbox"]);

    // Block B's mailbox (`hop-1`) so A -> B stays pending while B itself clears into C (`hop-2`).
    let hop1_box = sandbox
        .ork_home()
        .join("mail")
        .join(ork_sessions::key("claude-code", "hop-1"));
    fs::create_dir_all(&hop1_box).unwrap();
    fs::write(hop1_box.join("keep"), "").unwrap();
    fs::set_permissions(&hop1_box, fs::Permissions::from_mode(0o500)).unwrap();

    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", TO, json!({ "reason": "clear" })),
    );
    send(
        &sandbox,
        "claude-code",
        &event("SessionStart", "hop-1", json!({ "source": "clear" })),
    );
    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", "hop-1", json!({ "reason": "clear" })),
    );
    send(
        &sandbox,
        "claude-code",
        &event("SessionStart", "hop-2", json!({ "source": "clear" })),
    );

    // Keep `hop-1`'s mailbox read-only: A's mail must jump straight into `hop-2` without touching `hop-1`.
    let delivered = send(
        &sandbox,
        "claude-code",
        &prompt("claude-code", "hop-2", "/"),
    )
    .unwrap();
    assert!(delivered.contains("> skip middle mailbox\n"), "{delivered}");
    fs::set_permissions(&hop1_box, fs::Permissions::from_mode(0o700)).unwrap();
    let in_hop1: Vec<_> = fs::read_dir(&hop1_box)
        .unwrap()
        .filter_map(|e| e.ok().and_then(|it| it.file_name().into_string().ok()))
        .collect();
    assert_eq!(in_hop1, ["keep"]);

    // Verify an 8-step chain (`c-0 -> c-1 -> ... -> c-8`) resolves directly to `c-8`.
    let chain = two("claude-code");
    mail(&chain, &[&name(&chain, TO), "across eight clears"]);
    let mut blocked = Vec::new();
    for step in 1..=7 {
        let mid_box = chain
            .ork_home()
            .join("mail")
            .join(ork_sessions::key("claude-code", &format!("c-{step}")));
        fs::create_dir_all(&mid_box).unwrap();
        fs::write(mid_box.join("keep"), "").unwrap();
        fs::set_permissions(&mid_box, fs::Permissions::from_mode(0o500)).unwrap();
        blocked.push(mid_box);
    }
    let mut prev = TO.to_owned();
    for step in 1..=8 {
        let next = format!("c-{step}");
        send(
            &chain,
            "claude-code",
            &event("SessionEnd", &prev, json!({ "reason": "clear" })),
        );
        send(
            &chain,
            "claude-code",
            &event("SessionStart", &next, json!({ "source": "clear" })),
        );
        prev = next;
    }
    let end_mail = send(&chain, "claude-code", &prompt("claude-code", "c-8", "/")).unwrap();
    assert!(end_mail.contains("> across eight clears\n"), "{end_mail}");
    for mid_box in blocked {
        fs::set_permissions(&mid_box, fs::Permissions::from_mode(0o700)).unwrap();
    }
}

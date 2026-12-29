//! Session `account` and worktree `branch` fields in `ork status --json`.

use std::fs::{self, File};

use serde_json::{Value, json};

use crate::harness::{agy_event, event, prompt, send, session, sessions};
use crate::quota::{agy, claude, codex, login, read as read_quota};
use crate::support::Sandbox;

fn end_claude(sandbox: &Sandbox) {
    let settings = json!({ "model": "claude-opus-5-6", "effort": { "level": "xhigh" } });
    let prompt = event("UserPromptSubmit", super::ID, settings);
    send(sandbox, "claude-code", &prompt);
    let end = event("SessionEnd", super::ID, json!({ "reason": "other" }));
    send(sandbox, "claude-code", &end);
    assert_eq!(sessions(sandbox), [] as [Value; 0]);
}

#[test]
fn claude_resume_recovers_only_missing_settings_after_session_end() {
    let sandbox = Sandbox::new();
    let resume = |fields| {
        send(
            &sandbox,
            "claude-code",
            &event("SessionStart", super::ID, fields),
        )
    };
    end_claude(&sandbox);
    resume(json!({ "source": "resume" }));
    let listed = session(&sandbox);
    assert_eq!(listed["model"], "claude-opus-5-6");
    assert_eq!(listed["effort"], "xhigh");
    assert_eq!(listed["state"], "idle");
    assert!(listed["started"].is_null());

    end_claude(&sandbox);
    resume(json!({ "source": "resume", "effort": { "level": "low" } }));
    assert_eq!(session(&sandbox)["model"], "claude-opus-5-6");
    assert_eq!(session(&sandbox)["effort"], "low");

    end_claude(&sandbox);
    resume(json!({ "source": "resume", "model": "claude-sonnet-5" }));
    assert_eq!(session(&sandbox)["model"], "claude-sonnet-5");
    assert!(session(&sandbox)["effort"].is_null());
}

#[test]
fn claude_resume_rejects_another_account_or_a_fresh_start() {
    for source in ["resume", "startup"] {
        let sandbox = Sandbox::new();
        end_claude(&sandbox);
        let start = event("SessionStart", super::ID, json!({ "source": source }));
        let mut hook = sandbox.prepare(&["hook", "claude-code"]);
        if source == "resume" {
            hook = hook.env("CLAUDE_CONFIG_DIR", sandbox.user_home().join(".another"));
        }
        assert_eq!(hook.input(&start.to_string()).run().code, Some(0));
        let listed = session(&sandbox);
        assert!(listed["model"].is_null());
        assert!(listed["effort"].is_null());
    }
}

#[test]
fn claude_resume_after_a_killed_process_keeps_only_recent_settings() {
    for pruned in [false, true] {
        let sandbox = Sandbox::new();
        let ork = env!("CARGO_BIN_EXE_ork");
        let old = sandbox.program("/bin/sh", &["-c", "\"$0\" hook claude-code; exit", ork]);
        let last = event("UserPromptSubmit", super::ID, json!({ "model": "opus" }));
        assert_eq!(old.input(&last.to_string()).run().code, Some(0));
        assert_eq!(sessions(&sandbox), [] as [Value; 0]);
        if pruned {
            send(&sandbox, "codex", &prompt("codex", "other", "/"));
        }
        let start = event("SessionStart", super::ID, json!({ "source": "resume" }));
        send(&sandbox, "claude-code", &start);
        let resumed = sessions(&sandbox)
            .into_iter()
            .find(|s| s["id"] == super::ID)
            .unwrap();
        assert_eq!(resumed["model"], "opus");
        assert_eq!(resumed["state"], "idle");
    }
}

#[test]
fn claude_resume_discards_expired_settings() {
    let sandbox = Sandbox::new();
    end_claude(&sandbox);
    let hint = fs::read_dir(sandbox.ork_home().join("sessions"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "resume"))
        .unwrap();
    let mut saved: Value = serde_json::from_slice(&fs::read(&hint).unwrap()).unwrap();
    saved["at"] = json!(1);
    fs::write(&hint, saved.to_string()).unwrap();
    let start = event("SessionStart", super::ID, json!({ "source": "resume" }));
    send(&sandbox, "claude-code", &start);
    assert!(session(&sandbox)["model"].is_null());
    assert!(session(&sandbox)["effort"].is_null());
    assert!(!hint.exists());
}

#[test]
fn session_account_matches_quota_json_across_harnesses_and_homes() {
    let sandbox = Sandbox::new();
    claude(&sandbox, "Current session: 20% used");
    login(&sandbox, ".claude-work");
    codex(
        &sandbox,
        &json!({ "rateLimits": { "primary": { "usedPercent": 10, "windowDurationMins": 300 } } }),
    );
    agy(&sandbox);

    let quota = read_quota(&sandbox, &[]);
    let quota_accounts: Vec<(String, String)> = quota["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["harness"].as_str().unwrap().to_owned(),
                entry["account"].as_str().unwrap().to_owned(),
            )
        })
        .collect();

    send(
        &sandbox,
        "claude-code",
        &prompt("claude-code", "c-usual", "/"),
    );
    let second_home = sandbox.user_home().join(".claude-work");
    let custom_claude = sandbox
        .prepare(&["hook", "claude-code"])
        .env("CLAUDE_CONFIG_DIR", &second_home)
        .input(&prompt("claude-code", "c-work", "/").to_string())
        .run();
    assert_eq!(custom_claude.code, Some(0));
    send(&sandbox, "codex", &prompt("codex", "x-usual", "/"));
    send(
        &sandbox,
        "antigravity",
        &agy_event("PreInvocation", "a-usual", "a-usual"),
    );

    let listed = sessions(&sandbox);
    assert_eq!(listed.len(), 4);
    for entry in &listed {
        let pair = (
            entry["harness"].as_str().unwrap().to_owned(),
            entry["account"].as_str().unwrap().to_owned(),
        );
        assert!(
            quota_accounts.contains(&pair),
            "session pair {pair:?} not in quota {quota_accounts:?}"
        );
    }

    // An explicit credential variable overrides the home login for that session.
    let api_run = sandbox
        .prepare(&["hook", "claude-code"])
        .env("ANTHROPIC_API_KEY", "sk-stand-in")
        .input(&prompt("claude-code", "c-key", "/").to_string())
        .run();
    assert_eq!(api_run.code, Some(0));
    let by_key = sessions(&sandbox)
        .into_iter()
        .find(|it| it["id"] == "c-key")
        .unwrap();
    assert_eq!(by_key["account"], "ANTHROPIC_API_KEY");
}

#[test]
fn status_json_reads_the_checked_out_branch_live_without_git() {
    let sandbox = Sandbox::new();
    let (main, second) = sandbox.repository();
    fs::write(main.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    let linked_head = main.join(".git/worktrees/fix/HEAD");
    fs::write(&linked_head, "ref: refs/heads/feat/herdr-labels\n").unwrap();

    for (id, cwd) in [
        ("in-main", main.join("src")),
        ("in-linked", second.clone()),
        ("outside", sandbox.path("bin")),
    ] {
        send(
            &sandbox,
            "codex",
            &event("UserPromptSubmit", id, json!({ "cwd": cwd })),
        );
    }
    let branch_of = |id: &str| {
        sessions(&sandbox)
            .into_iter()
            .find(|it| it["id"] == id)
            .unwrap()["branch"]
            .clone()
    };
    assert_eq!(branch_of("in-main"), json!("main"));
    assert_eq!(branch_of("in-linked"), json!("feat/herdr-labels"));
    assert_eq!(branch_of("outside"), Value::Null);

    // Switching HEAD updates status --json at once without another hook or git binary.
    fs::write(&linked_head, "ref: refs/heads/fix/switched\n").unwrap();
    assert_eq!(branch_of("in-linked"), json!("fix/switched"));

    // Detached HEAD reports null, and plain text output does not change shape.
    fs::write(&linked_head, "0123456789abcdef0123456789abcdef01234567\n").unwrap();
    assert_eq!(branch_of("in-linked"), Value::Null);

    let solo = Sandbox::new();
    send(&solo, "codex", &prompt("codex", "s-1", "/"));
    assert_eq!(session(&solo)["branch"], Value::Null);
    let text = solo.ork(&["status"]).stdout;
    assert!(!text.contains("null"), "{text}");
}

#[test]
fn herdr_unlabel_attempt_is_saved_for_a_herdr_terminal_and_cleaned_up_on_prune() {
    let sandbox = Sandbox::new();
    let locks = sandbox.user_home().join(".gemini/antigravity-cli/presence");
    fs::create_dir_all(&locks).unwrap();
    let lock = File::create(locks.join("gone-1.lock")).unwrap();
    lock.lock().unwrap();
    send(
        &sandbox,
        "antigravity",
        &agy_event("PreInvocation", "gone-1", "gone-1"),
    );
    drop(lock);

    let marker = sandbox.ork_home().join("sessions").join(format!(
        "{}.unlabeled",
        ork_sessions::key("antigravity", "gone-1")
    ));
    // Outside Herdr, looking does not claim the Herdr cleanup attempt.
    assert_eq!(sandbox.ork(&["status", "--json"]).code, Some(0));
    assert!(!marker.exists());

    // Inside a Herdr terminal, the first check claims the single attempt, even if the socket fails.
    let in_herdr = sandbox
        .prepare(&["status", "--json"])
        .env("HC_TERMINAL_ID", "t1")
        .env("HC_TERMINAL_SOCKET", sandbox.path("missing.sock"))
        .run();
    assert_eq!(in_herdr.code, Some(0));
    assert!(marker.exists());

    // Starting the next session prunes both the dead session file and its marker.
    send(&sandbox, "codex", &prompt("codex", "next", "/"));
    assert!(!marker.exists());
}

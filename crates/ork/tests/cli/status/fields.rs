//! Session `account` and worktree `branch` fields in `ork status --json`.

use std::fs;

use serde_json::{Value, json};

use crate::harness::{agy_event, event, prompt, send, session, sessions};
use crate::quota::{agy, claude, codex, login, read as read_quota};
use crate::support::Sandbox;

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

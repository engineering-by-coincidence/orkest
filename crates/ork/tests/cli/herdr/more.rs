//! Nested turns, resumed terminals, missing variables, hung cores, quota renewal, and workers.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::core::StandInCore;
use super::{ID, send_in};
use crate::harness::{agent, agy_event, event, name, prompt, send, stop};
use crate::quota::{change_saved, claude, codex, read as read_quota};
use crate::support::{Sandbox, wait_until};
use crate::worker::{install, print, wait_for_words};

fn cli_calls(sandbox: &Sandbox, cli: &str) -> usize {
    fs::read_to_string(sandbox.user_home().join(format!("{cli}-calls")))
        .unwrap_or_default()
        .lines()
        .count()
}

#[test]
fn nested_turn_and_workers_leave_terminal_alone_and_resume_clears_former_terminal() {
    let sandbox = Sandbox::new();
    let core = StandInCore::start(&sandbox);
    core.add_own_terminal("t1", Path::new("/"));
    core.add_own_terminal("t2", Path::new("/"));

    send_in(
        &sandbox,
        &core,
        "t1",
        "claude-code",
        &prompt("claude-code", "outer", "/"),
    );
    let outer_name = name(&sandbox, "outer");

    // An inner `claude -p` session running during outer's turn leaves t1's labels untouched.
    send_in(
        &sandbox,
        &core,
        "t1",
        "claude-code",
        &prompt("claude-code", "inner", "/"),
    );
    assert_eq!(core.labels("t1").get("ork.session").unwrap(), "outer");
    send_in(
        &sandbox,
        &core,
        "t1",
        "claude-code",
        &event("SessionEnd", "inner", Value::Null),
    );
    assert_eq!(core.labels("t1").get("ork.session").unwrap(), "outer");
    assert_eq!(core.labels("t1").get("ork.name").unwrap(), &outer_name);

    // A worker (`ORK_RUN` set) never touches session labels or sockets.
    core.clear_calls();
    let worker_hook = core
        .attach(sandbox.prepare(&["hook", "claude-code"]), "t1")
        .env("ORK_RUN", "1")
        .input(&prompt("claude-code", "worker-s", "/").to_string())
        .run();
    assert_eq!(worker_hook.code, Some(0));
    assert_eq!(core.calls(), [] as [(String, Value); 0]);

    // Once outer stops and is resumed in t2, its labels move to t2 and disappear from t1.
    send_in(
        &sandbox,
        &core,
        "t1",
        "claude-code",
        &stop("claude-code", "outer"),
    );
    send_in(
        &sandbox,
        &core,
        "t2",
        "claude-code",
        &prompt("claude-code", "outer", "/"),
    );
    assert_eq!(core.labels("t1"), BTreeMap::new());
    assert_eq!(core.labels("t2").get("ork.session").unwrap(), "outer");
    assert_eq!(core.labels("t2").get("ork.name").unwrap(), &outer_name);
}

#[test]
fn missing_variables_cost_nothing_and_a_silent_core_never_holds_up_a_hook() {
    let sandbox = Sandbox::new();
    let core = StandInCore::start(&sandbox);
    core.add_own_terminal("t1", Path::new("/"));

    // Neither variable, or only one of the two: zero socket connections.
    send(&sandbox, "claude-code", &prompt("claude-code", ID, "/"));
    sandbox
        .prepare(&["hook", "claude-code"])
        .env("HC_TERMINAL_ID", "t1")
        .input(&prompt("claude-code", ID, "/").to_string())
        .run();
    sandbox
        .prepare(&["hook", "claude-code"])
        .env("HC_TERMINAL_SOCKET", core.socket())
        .input(&prompt("claude-code", ID, "/").to_string())
        .run();
    assert_eq!(core.calls(), [] as [(String, Value); 0]);

    // A core that accepts connections and never replies finishes within the 300 ms budget.
    let silent = StandInCore::silent(&sandbox);
    let started = Instant::now();
    let run = send_in(
        &sandbox,
        &silent,
        "t1",
        "claude-code",
        &prompt("claude-code", ID, "/"),
    );
    assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""));
    assert!(
        started.elapsed() < Duration::from_millis(1500),
        "hook took {:?}",
        started.elapsed()
    );
}

#[test]
fn a_fresh_reading_on_file_sets_ork_quota_without_calling_any_cli() {
    let sandbox = Sandbox::new();
    let core = StandInCore::start(&sandbox);
    core.add_own_terminal("t1", Path::new("/"));

    claude(
        &sandbox,
        "Current session: 85% used\nCurrent week (all models): 63% used\nCurrent week (Fable): 20% used\nCurrent week (Opus): 10% used",
    );
    read_quota(&sandbox, &[]);
    assert_eq!(cli_calls(&sandbox, "claude"), 1);

    let fable_prompt = event("UserPromptSubmit", ID, json!({ "model": "claude-fable-5" }));
    send_in(&sandbox, &core, "t1", "claude-code", &fable_prompt);
    assert_eq!(cli_calls(&sandbox, "claude"), 1);

    let quota_text = core.labels("t1").get("ork.quota").cloned().unwrap();
    assert!(!quota_text.contains(".claude") && !quota_text.contains("account"));
    let quota_json: Value = serde_json::from_str(&quota_text).unwrap();
    let windows = quota_json["windows"].as_array().unwrap();
    assert_eq!(windows.len(), 3, "{quota_text}");
    assert_eq!(
        (&windows[0]["name"], &windows[0]["left"]),
        (&json!("5h"), &json!(15.0))
    );
    assert_eq!(windows[0].get("pool"), None);
    assert_eq!(
        (&windows[1]["name"], &windows[1]["left"]),
        (&json!("weekly"), &json!(37.0))
    );
    assert_eq!(
        (&windows[2]["pool"], &windows[2]["left"]),
        (&json!("Fable"), &json!(80.0))
    );
}

#[test]
fn ork_quota_holds_windows_alone_and_is_absent_or_removed_when_only_credits_apply() {
    let sandbox = Sandbox::new();
    let core = StandInCore::start(&sandbox);
    core.add_own_terminal("t1", Path::new("/"));
    core.add_own_terminal("t2", Path::new("/"));

    codex(
        &sandbox,
        &json!({
            "rateLimits": {
                "limitId": "codex",
                "primary": {"usedPercent": 25, "windowDurationMins": 10080, "resetsAt": 1_900_000_000_u64},
                "credits": {"hasCredits": true, "unlimited": false, "balance": "42.50"}
            },
            "rateLimitResetCredits": {"availableCount": 3}
        }),
    );
    read_quota(&sandbox, &[]);
    change_saved(&sandbox, |saved| {
        saved[0]["usage"]["credits"]["spent"] = json!(10.0);
        saved[0]["usage"]["credits"]["spent_month"] = json!(4.0);
        saved[0]["usage"]["credits"]["parts"] =
            json!([{"name": "Bonus", "left": 42.5, "expires": null}]);
    });

    let codex_prompt = |id: &str| event("UserPromptSubmit", id, json!({ "model": "gpt-5.4" }));
    send_in(&sandbox, &core, "t1", "codex", &codex_prompt("cx-quota"));

    let quota_text = core.labels("t1").get("ork.quota").cloned().unwrap();
    for word in ["credits", "42.5", "parts", "spent", "banked_resets"] {
        assert!(
            !quota_text.contains(word),
            "unexpected `{word}`: {quota_text}"
        );
    }
    let quota_json: Value = serde_json::from_str(&quota_text).unwrap();
    assert_eq!(
        (quota_json.get("credits"), &quota_json["windows"][0]["left"]),
        (None, &json!(75.0))
    );

    change_saved(&sandbox, |saved| {
        saved[0]["usage"]["pools"][0]["name"] = json!("GPT-5.3-Codex-Spark");
    });
    send_in(&sandbox, &core, "t2", "codex", &codex_prompt("cx-credits"));
    assert!(!core.labels("t2").contains_key("ork.quota"));
    send_in(&sandbox, &core, "t1", "codex", &codex_prompt("cx-quota"));
    assert!(!core.labels("t1").contains_key("ork.quota"));
}

#[test]
fn a_ten_minute_old_reading_refreshes_that_account_alone_once_in_the_background() {
    let sandbox = Sandbox::new();
    let core = StandInCore::start(&sandbox);
    core.add_own_terminal("t1", Path::new("/"));

    claude(&sandbox, "Current session: 85% used");
    codex(
        &sandbox,
        &json!({ "rateLimits": { "primary": { "usedPercent": 50, "windowDurationMins": 300 } } }),
    );
    read_quota(&sandbox, &[]);

    // Replace claude with a slow updated reading and age both saved readings past 10 minutes.
    claude(&sandbox, "Current session: 10% used");
    let base_script = fs::read_to_string(sandbox.path("bin/claude")).unwrap();
    sandbox.script("bin/claude", &format!("/bin/sleep 0.2\n{base_script}"));
    change_saved(&sandbox, |saved| {
        for entry in saved.as_array_mut().unwrap() {
            let old = entry["read"].as_u64().unwrap() - 605;
            entry["read"] = json!(old);
            entry["tried"] = json!(old);
        }
    });

    // Outside Herdr, an old reading starts no background probe.
    let fable_prompt = event("UserPromptSubmit", ID, json!({ "model": "claude-fable-5" }));
    send(&sandbox, "claude-code", &fable_prompt);
    assert_eq!(cli_calls(&sandbox, "claude"), 1);

    // Concurrent hooks in Herdr return at once, start at most one refresh, and ask only claude.
    let started = Instant::now();
    let hooks = [(); 4].map(|()| {
        core.attach(sandbox.prepare(&["hook", "claude-code"]), "t1")
            .input(&fable_prompt.to_string())
            .start()
    });
    for hook in hooks {
        assert_eq!(hook.finish().code, Some(0));
    }
    assert!(started.elapsed() < Duration::from_millis(500));

    wait_until("renewed ork.quota label", || {
        core.labels("t1")
            .get("ork.quota")
            .is_some_and(|q| q.contains(r#""left":90.0"#))
    });
    assert_eq!(cli_calls(&sandbox, "claude"), 2);
    assert_eq!(cli_calls(&sandbox, "codex"), 1);
    assert_eq!(
        read_quota(&sandbox, &["--cached"])["accounts"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn a_worker_opens_a_follower_terminal_below_its_session_and_closes_when_done() {
    let sandbox = Sandbox::new();
    let core = StandInCore::start(&sandbox);
    core.add_terminal("t1", Some(11), Path::new("/"), None);
    core.add_own_terminal("t2", Path::new("/"));

    // Session s-caller lives on t2, even if HC_TERMINAL_ID in the run command points at t1.
    send_in(
        &sandbox,
        &core,
        "t2",
        "claude-code",
        &prompt("claude-code", "s-caller", "/"),
    );

    let go = sandbox.path("go");
    let stream = r#"{"type":"thread.started","thread_id":"s-1"}
{"type":"item.completed","item":{"type":"reasoning","text":"Thinking first."}}
{"type":"item.completed","item":{"type":"agent_message","text":"ANSWER"}}"#;
    let work = format!(
        "{}\nuntil [ -e '{}' ]; do /bin/sleep 0.02; done\n{}",
        print(stream),
        go.display(),
        print(r#"{"type":"turn.completed"}"#)
    );
    install(&sandbox, "codex", &work);

    let long_task = format!("{} extra\nSecond line ignored.", "Fix ".repeat(30));
    let args = [
        "run", "--harness", "codex", "--model", "gpt-5.4", "--effort", "high", &long_task,
    ];
    let running = core
        .attach(agent(&sandbox, "claude-code", "s-caller", &args), "t1")
        .start();

    wait_for_words(&sandbox);
    wait_until("worker follower terminal", || !core.spawned().is_empty());
    let spawned = &core.spawned()[0];
    assert_eq!(spawned.parent.as_deref(), Some("t2"));
    assert!(spawned.rm && spawned.no_notify);
    assert_eq!(spawned.argv[1..], ["run", "follow", "1", "--view"]);
    assert_eq!(spawned.labels.get("ork.run").unwrap(), "1");
    assert_eq!(spawned.labels.get("ork.harness").unwrap(), "codex");
    assert_eq!(spawned.labels.get("ork.model").unwrap(), "gpt-5.4");
    assert_eq!(spawned.labels.get("ork.effort").unwrap(), "high");
    assert_eq!(spawned.labels.get("ork.state").unwrap(), "working");
    let focus = spawned.labels.get("ork.focus").unwrap();
    assert_eq!(focus.chars().count(), 100);
    assert!(focus.ends_with("...") && !focus.contains("Second line"));

    assert!(
        core.terminals()
            .iter()
            .any(|it| it.address == spawned.address)
    );
    fs::write(&go, "").unwrap();
    assert_eq!(running.finish().stdout, "ANSWER\n");
    wait_until("follower terminal closed", || {
        core.terminals()
            .iter()
            .all(|it| it.address != spawned.address)
    });
    let output = &core.follower_outputs()[0];
    assert!(output.contains("thinking: Thinking first."), "{output}");
    assert!(output.contains("ANSWER"), "{output}");
}

#[test]
fn a_refused_run_opens_no_follower_terminal() {
    let sandbox = Sandbox::new();
    let core = StandInCore::start(&sandbox);
    core.add_own_terminal("t1", Path::new("/"));

    claude(&sandbox, "Current session: 100% used");
    read_quota(&sandbox, &[]);
    install(&sandbox, "claude", &print(crate::worker::WORKERS[0].2));

    for args in [
        [
            "run", "--harness", "opencode", "--model", "claude-opus-4-6", "No.",
        ],
        [
            "run", "--harness", "claude-code", "--model", "claude-opus-4-6", "No.",
        ],
    ] {
        let refused = core.attach(sandbox.prepare(&args), "t1").run();
        assert_eq!(refused.code, Some(1), "{}", refused.stderr);
    }
    assert_eq!(core.spawned().len(), 0);
}

#[test]
fn a_worker_goes_on_silently_when_the_herdr_socket_fails() {
    let sandbox = Sandbox::new();
    install(&sandbox, "codex", &print(crate::worker::WORKERS[1].2));
    let broken = sandbox
        .prepare(&[
            "consult", "--harness", "codex", "--model", "gpt-5.4", "Quick?",
        ])
        .env("HC_TERMINAL_ID", "t1")
        .env("HC_TERMINAL_SOCKET", sandbox.path("missing.sock"))
        .run();
    assert_eq!((broken.code, broken.stdout.as_str()), (Some(0), "ANSWER\n"));
    assert!(!broken.stderr.contains("missing.sock"), "{}", broken.stderr);
}

#[test]
fn killed_sessions_lose_labels_once_within_budget_and_status_skips_socket_when_none_are_gone() {
    let sandbox = Sandbox::new();
    let core = StandInCore::start(&sandbox);
    for address in ["t1", "t2", "t3"] {
        core.add_own_terminal(address, Path::new("/"));
    }
    core.set_label("t3", "user.tag", "keep");

    // Open `live` on t1, and two Antigravity sessions on t2 and t3 whose locks will drop.
    send_in(
        &sandbox,
        &core,
        "t1",
        "claude-code",
        &prompt("claude-code", "live", "/"),
    );
    let locks = sandbox.user_home().join(".gemini/antigravity-cli/presence");
    fs::create_dir_all(&locks).unwrap();
    let lock_one = File::create(locks.join("dead-1.lock")).unwrap();
    let lock_two = File::create(locks.join("dead-2.lock")).unwrap();
    lock_one.lock().unwrap();
    lock_two.lock().unwrap();
    send_in(
        &sandbox,
        &core,
        "t2",
        "antigravity",
        &agy_event("PreInvocation", "dead-1", "dead-1"),
    );
    send_in(
        &sandbox,
        &core,
        "t3",
        "antigravity",
        &agy_event("PreInvocation", "dead-2", "dead-2"),
    );

    // While nobody is gone, `ork status --json` in Herdr makes zero socket connections.
    core.clear_calls();
    let status = core
        .attach(sandbox.prepare(&["status", "--json"]), "t1")
        .run();
    assert_eq!(status.code, Some(0));
    assert_eq!(core.calls(), [] as [(String, Value); 0]);

    // Both Antigravity sessions die without `SessionEnd`. Running outside Herdr neither touches the
    // socket nor spends the one Herdr cleanup attempt.
    drop((lock_one, lock_two));
    assert_eq!(sandbox.ork(&["status", "--json"]).code, Some(0));
    assert_eq!(core.calls(), [] as [(String, Value); 0]);

    // Running in Herdr clears both surviving terminals in one `terminal.list`, leaving `live` alone.
    let status = core
        .attach(sandbox.prepare(&["status", "--json"]), "t1")
        .run();
    assert_eq!(status.code, Some(0));
    assert_eq!(core.labels("t1").get("ork.session").unwrap(), "live");
    assert_eq!(core.labels("t2"), BTreeMap::new());
    assert_eq!(
        core.labels("t3"),
        BTreeMap::from([("user.tag".into(), "keep".into())])
    );
    let list_calls = core
        .calls()
        .into_iter()
        .filter(|(method, _)| method == "terminal.list")
        .count();
    assert_eq!(list_calls, 1);

    // At most one attempt for each: a second `status --json` makes zero socket calls, and pruning
    // later when a new session starts does not try `dead-1` again either.
    core.set_label("t2", "ork.session", "dead-1");
    core.clear_calls();
    assert_eq!(
        core.attach(sandbox.prepare(&["status", "--json"]), "t1")
            .run()
            .code,
        Some(0)
    );
    assert_eq!(core.calls(), [] as [(String, Value); 0]);
    send_in(
        &sandbox,
        &core,
        "t1",
        "claude-code",
        &prompt("claude-code", "after", "/"),
    );
    assert_eq!(core.labels("t2").get("ork.session").unwrap(), "dead-1");
}

#[test]
fn many_killed_sessions_share_one_silent_core_budget() {
    let sandbox = Sandbox::new();
    let locks = sandbox.user_home().join(".gemini/antigravity-cli/presence");
    fs::create_dir_all(&locks).unwrap();
    let silent = StandInCore::silent(&sandbox);
    let mut guards = Vec::new();
    for index in 0..6 {
        let id = format!("hung-{index}");
        let file = File::create(locks.join(format!("{id}.lock"))).unwrap();
        file.lock().unwrap();
        send(
            &sandbox,
            "antigravity",
            &agy_event("PreInvocation", &id, &id),
        );
        guards.push(file);
    }
    drop(guards);
    let started = Instant::now();
    let run = silent
        .attach(sandbox.prepare(&["status", "--json"]), "t1")
        .run();
    assert_eq!(run.code, Some(0));
    assert!(
        started.elapsed() < Duration::from_millis(1200),
        "status took {:?}",
        started.elapsed()
    );
}

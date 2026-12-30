//! Quota exhaustion refusals, single-account refreshes, policy credits, and mid-run credit stops.

use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::quota::{agy, change_saved, claude, codex as codex_quota, kiro};
use crate::support::Sandbox;
use crate::worker::{WORKERS, install, print};

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is after 1970")
        .as_secs()
}

fn write_policy(sandbox: &Sandbox, policy: &Value) {
    let file = sandbox.user_home().join(".config/ork/policy.json");
    let parent = file.parent().expect("policy has a parent directory");
    fs::create_dir_all(parent).expect("policy directory can be created");
    fs::write(file, policy.to_string()).expect("policy can be written");
}

/// Installs a CLI that answers quota requests when `ORK_RUN=quota` and worker turns otherwise.
fn quota_and_worker(sandbox: &Sandbox, program: &str, quota_script: &str, worker_output: &str) {
    let quota_body =
        fs::read_to_string(sandbox.path(quota_script)).expect("quota script was written");
    let quota_body = quota_body.trim_start_matches("#!/bin/sh\n");
    let worker_body = print(worker_output);
    let combined = format!(
        "if [ \"$ORK_RUN\" = quota ]; then\n{quota_body}\nexit $?\nfi\n/bin/cat > /dev/null\n{worker_body}"
    );
    sandbox.script(&format!("bin/{program}"), &combined);
}

#[test]
fn only_the_used_account_is_refreshed_when_due_and_saved_exhaustion_still_counts() {
    let sandbox = Sandbox::new();
    claude(
        &sandbox,
        "Current session: 20% used\nCurrent week (Fable): 100% used · resets Jan 2 at 9pm (UTC)",
    );
    codex_quota(
        &sandbox,
        &json!({"rateLimits":{"limitId":"codex","primary":{"usedPercent":10,"windowDurationMins":300}}}),
    );
    agy(&sandbox);
    kiro(&sandbox, false);
    assert_eq!(sandbox.ork(&["quota", "--json"]).code, Some(0));
    fs::rename(sandbox.path("bin/claude"), sandbox.path("claude-quota")).unwrap();
    quota_and_worker(&sandbox, "claude", "claude-quota", WORKERS[0].2);
    fs::rename(sandbox.path("bin/codex"), sandbox.path("codex-quota")).unwrap();
    quota_and_worker(&sandbox, "codex", "codex-quota", WORKERS[1].2);

    let calls = |s: &Sandbox| {
        ["claude-calls", "codex-calls", "agy-calls"].map(|f| {
            fs::read_to_string(s.user_home().join(f))
                .unwrap_or_default()
                .lines()
                .count()
        })
    };
    assert_eq!(calls(&sandbox), [1, 1, 1]);
    let fresh = sandbox.ork(&["run", "--harness", "codex", "--model", "gpt-6-sol", "Go."]);
    assert_eq!((fresh.code, calls(&sandbox)), (Some(0), [1, 1, 1]));

    change_saved(&sandbox, |saved| {
        for entry in saved.as_array_mut().unwrap() {
            entry["tried"] = json!(0);
        }
    });
    let refreshed = sandbox.ork(&["run", "--harness", "codex", "--model", "gpt-6-sol", "Go."]);
    assert_eq!((refreshed.code, calls(&sandbox)), (Some(0), [1, 2, 1]));
    let raw = fs::read(sandbox.ork_home().join("quota/readings.json")).unwrap();
    let saved: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(saved.as_array().unwrap().len(), 4);

    // Failed refresh still refuses an un-reset limit on file, while other models and reset limits pass.
    change_saved(&sandbox, |saved| saved[0]["tried"] = json!(0));
    install(&sandbox, "claude", &print(WORKERS[0].2));
    let fable = [
        "run", "--harness", "claude-code", "--model", "claude-fable-5", "Go.",
    ];
    let still_used_up = sandbox.ork(&fable);
    assert_eq!(still_used_up.code, Some(1));
    assert!(
        still_used_up.stderr.contains("Fable weekly"),
        "{}",
        still_used_up.stderr
    );

    let opus = sandbox.ork(&[
        "run", "--harness", "claude-code", "--model", "claude-opus-4-6", "Go.",
    ]);
    assert_eq!((opus.code, opus.stdout.as_str()), (Some(0), "ANSWER\n"));
    change_saved(&sandbox, |s| {
        s[0]["read"] = json!(10);
        s[0]["usage"]["pools"][1]["windows"][0]["resets"] = json!(20);
    });
    let after_reset = sandbox.ork(&fable);
    assert_eq!(
        (after_reset.code, after_reset.stdout.as_str()),
        (Some(0), "ANSWER\n")
    );
}

#[test]
fn codex_requires_recent_allowance_or_readable_log_before_starting() {
    let sandbox = Sandbox::new();
    let now = now_secs();
    install(&sandbox, "codex", &print(WORKERS[1].2));
    let codex_dir = sandbox.user_home().join(".codex");
    fs::create_dir_all(&codex_dir).unwrap();
    fs::write(codex_dir.join("sessions"), "not a directory").unwrap();

    let run_codex = ["run", "--harness", "codex", "--model", "gpt-6-sol", "Go."];
    let no_reading = sandbox.ork(&run_codex);
    assert_eq!(no_reading.code, Some(1));
    assert!(no_reading.stderr.contains("cannot watch its session log"));
    assert!(!sandbox.ork_home().join("runs").exists());

    let quota_dir = sandbox.ork_home().join("quota");
    fs::create_dir_all(&quota_dir).unwrap();
    let write_codex_reading = |read: u64, left: f64, resets: u64| {
        let payload = json!([{
            "account": { "harness": "codex", "account": codex_dir.display().to_string(), "name": "Codex" },
            "tried": 0, "read": read, "problem": null,
            "usage": {
                "plan": "pro",
                "pools": [{ "name": null, "windows": [{ "name": "5h", "minutes": 300, "left": left, "resets": resets }] }],
                "credits": { "left": 10.0, "unlimited": false },
            }
        }]);
        fs::write(quota_dir.join("readings.json"), payload.to_string()).unwrap();
    };

    write_codex_reading(now - 60, 0.0, now + 3600);
    let exhausted = sandbox.ork(&run_codex);
    assert_eq!(exhausted.code, Some(1));
    assert!(exhausted.stderr.contains("spend its bought credits"));

    for (read, left, resets) in [
        (now - 3605, 80.0, now + 3600),
        (now + 300, 80.0, now + 3600),
        (now - 60, 0.0, now - 10),
    ] {
        write_codex_reading(read, left, resets);
        let refused = sandbox.ork(&run_codex);
        assert_eq!(refused.code, Some(1));
        assert!(refused.stderr.contains("cannot watch its session log"));
    }

    write_codex_reading(now - 1800, 50.0, now + 3600);
    let recent_ok = sandbox.ork(&run_codex);
    assert_eq!(
        (recent_ok.code, recent_ok.stdout.as_str()),
        (Some(0), "ANSWER\n")
    );
}

#[test]
fn codex_spending_credits_right_before_exit_is_reported_at_final_log_check() {
    let sandbox = Sandbox::new();
    let rollout = sandbox
        .user_home()
        .join(".codex/sessions/2026/12/23/rollout-150000-s-1.jsonl");
    let rollout_dir = rollout.parent().unwrap();
    let hundred = r#"{"type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":100.0,"window_minutes":10080,"resets_at":1798322518},"secondary":null,"credits":{"has_credits":true,"unlimited":false,"balance":"12.50"}}}}"#;
    let fast_script = format!(
        "[ \"$ORK_RUN\" = quota ] && exit 1\n/bin/cat > /dev/null\n/bin/mkdir -p '{}'\n\
         /bin/cat <<'ROLLOUT' > '{}'\n{hundred}\nROLLOUT\n{}",
        rollout_dir.display(),
        rollout.display(),
        print(WORKERS[1].2),
    );
    sandbox.script("bin/codex", &fast_script);
    let rapid = sandbox.ork(&[
        "run", "--json", "--harness", "codex", "--model", "gpt-6-sol", "Fast.",
    ]);
    assert_eq!(rapid.code, Some(1), "{}", rapid.stderr);
    assert!(
        rapid.stderr.contains("began to spend credits"),
        "{}",
        rapid.stderr
    );
    let report: Value = serde_json::from_str(&rapid.stdout).unwrap();
    assert_eq!(report["failure"], "it began to spend credits");
}

#[test]
fn exhausted_matching_pools_and_kiro_zero_credits_refuse_while_other_pools_and_past_resets_pass() {
    let sandbox = Sandbox::new();
    let now = now_secs();
    let agy_payload = json!({"status":"SUCCESS","command":{"data":{"groups":[
        {
            "name":"Gemini Models",
            "buckets":[{"window":"5h","remaining_fraction":0.004,"reset_time":"2028-03-04T12:30:00Z"}]
        },
        {
            "name":"Claude & GPT-OSS",
            "buckets":[{"window":"weekly","remaining_fraction":0.005,"reset_time":"2028-03-04T12:30:00Z"}]
        }
    ]}}});
    sandbox.script("agy-quota", &format!("printf '%s\\n' '{agy_payload}'"));
    quota_and_worker(&sandbox, "agy", "agy-quota", WORKERS[2].2);

    // Gemini Models has 0.4% (< 0.5%) left -> refused for gemini-4-..., naming account, window and reset.
    let refused = sandbox.ork(&[
        "consult", "--harness", "antigravity", "--model", "gemini-4-carbon-high", "Why?",
    ]);
    assert_eq!(refused.code, Some(1));
    let account = sandbox.user_home().join(".gemini").display().to_string();
    assert!(refused.stderr.contains(&account), "{}", refused.stderr);
    assert!(
        refused.stderr.contains("Gemini Models 5h"),
        "{}",
        refused.stderr
    );
    assert!(refused.stderr.contains("resets in "), "{}", refused.stderr);

    // Claude & GPT-OSS has 0.5% left (not < 0.5%), and Gemini Models does not count for Claude -> allowed.
    let allowed = sandbox.ork(&[
        "consult", "--harness", "antigravity", "--model", "claude-sonnet-4-6", "Why?",
    ]);
    assert_eq!(
        (allowed.code, allowed.stdout.as_str()),
        (Some(0), "ANSWER\n")
    );

    // Reset between the reading and now does not refuse.
    change_saved(&sandbox, |saved| {
        saved[0]["read"] = json!(now - 20);
        saved[0]["usage"]["pools"][0]["windows"][0]["resets"] = json!(now - 5);
    });
    let past_reset = sandbox.ork(&[
        "consult", "--harness", "antigravity", "--model", "gemini-4-carbon-high", "Why?",
    ]);
    assert_eq!(
        (past_reset.code, past_reset.stdout.as_str()),
        (Some(0), "ANSWER\n")
    );

    // Kiro with zero credits left is refused, even when billingCycleReset was earlier today.
    let zero_kiro = json!({"jsonrpc":"2.0","id":2,"result":{"success":true,"data":{
        "planName":"Starter", "billingCycleReset":"2026-12-24",
        "usageBreakdowns":[{"resourceType":"CREDIT","hasLimit":true,"limit":50,"used":50}]
    }}});
    sandbox.script(
        "kiro-quota",
        &format!(
            "while read -r line; do case \"$line\" in \
             *'\"initialize\"'*) echo '{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{{}}}}' ;; \
             *'\"_kiro/account/getUsage\"'*) printf '%s\\n' '{zero_kiro}' ;; esac; done"
        ),
    );
    quota_and_worker(&sandbox, "kiro-cli", "kiro-quota", WORKERS[4].2);
    let kiro_refused = sandbox.ork(&["run", "--harness", "kiro", "--model", "auto", "Go."]);
    assert_eq!(kiro_refused.code, Some(1));
    let kiro_account = sandbox.user_home().join(".kiro").display().to_string();
    assert!(
        kiro_refused.stderr.contains(&kiro_account),
        "{}",
        kiro_refused.stderr
    );
    assert!(
        kiro_refused.stderr.contains("credits"),
        "{}",
        kiro_refused.stderr
    );
}

#[test]
fn codex_with_bought_credits_is_refused_unless_policy_allows_it_and_notes_when_it_does() {
    let sandbox = Sandbox::new();
    let now = now_secs();
    codex_quota(
        &sandbox,
        &json!({"rateLimits":{
            "limitId":"codex",
            "primary":{"usedPercent":100,"windowDurationMins":10080,"resetsAt":now + 7200},
            "credits":{"hasCredits":true,"unlimited":false,"balance":"12.50"}
        }}),
    );
    fs::rename(sandbox.path("bin/codex"), sandbox.path("codex-quota")).unwrap();
    quota_and_worker(&sandbox, "codex", "codex-quota", WORKERS[1].2);

    // No CLI flag and no environment variable can allow spending credits.
    assert_eq!(
        sandbox
            .ork(&[
                "run", "--allow-credits", "--harness", "codex", "--model", "gpt-6-sol", "Go.",
            ])
            .code,
        Some(2)
    );
    let refused = sandbox.ork_with(
        &["run", "--harness", "codex", "--model", "gpt-6-sol", "Go."],
        &[("ORK_ALLOW_CREDITS", OsStr::new("1"))],
    );
    assert_eq!(refused.code, Some(1));
    let account = sandbox.user_home().join(".codex").display().to_string();
    assert!(refused.stderr.contains(&account), "{}", refused.stderr);
    assert!(refused.stderr.contains("weekly"), "{}", refused.stderr);
    assert!(refused.stderr.contains("resets in "), "{}", refused.stderr);
    assert!(
        refused.stderr.contains("spend its bought credits"),
        "{}",
        refused.stderr
    );
    assert!(
        refused.stderr.contains("\"credits\": true"),
        "{}",
        refused.stderr
    );

    // Policy with "credits": true allows it, and ork notes in one line that it spends credits.
    write_policy(
        &sandbox,
        &json!({
            sandbox.path("").to_str().unwrap(): [
                { "harness": "codex", "model": "gpt-6-*", "credits": true }
            ]
        }),
    );
    let allowed = sandbox.ork(&["run", "--harness", "codex", "--model", "gpt-6-sol", "Go."]);
    assert_eq!(
        (allowed.code, allowed.stdout.as_str()),
        (Some(0), "ANSWER\n")
    );
    let credit_lines: Vec<_> = allowed
        .stderr
        .lines()
        .filter(|line| line.contains("spending bought credits"))
        .collect();
    assert_eq!(credit_lines.len(), 1, "{}", allowed.stderr);
}

fn install_mid_run_codex(sandbox: &Sandbox, rollout_lines: &str, kept_file: &Path) {
    let rollout = sandbox
        .user_home()
        .join(".codex/sessions/2026/12/23/rollout-150000-s-1.jsonl");
    let rollout_dir = rollout.parent().expect("rollout has a parent directory");
    let stopped = sandbox.path("stopped");
    let start = r#"{"type":"thread.started","thread_id":"s-1"}
{"type":"item.completed","item":{"type":"agent_message","text":"Working."}}"#;
    let finish = r#"{"type":"item.completed","item":{"type":"agent_message","text":"ANSWER"}}
{"type":"turn.completed"}"#;
    // The watchdog may interrupt as soon as the session and its credit event are visible.
    let script = format!(
        "[ \"$ORK_RUN\" = quota ] && exit 1\n\
         /bin/cat > /dev/null\n\
         echo partial > '{}'\n\
         /bin/mkdir -p '{}'\n\
         trap 'echo > \"{}\"; exit 1' INT\n\
         {}\n\
         /bin/cat <<'ROLLOUT' > '{}'\n{rollout_lines}\nROLLOUT\n\
         i=0; while [ $((i += 1)) -le 60 ]; do /bin/sleep 0.05; done\n\
         {}",
        kept_file.display(),
        rollout_dir.display(),
        stopped.display(),
        print(start),
        rollout.display(),
        print(finish),
    );
    sandbox.script("bin/codex", &script);
}

#[test]
fn codex_spending_credits_mid_run_is_interrupted_keeping_work_unless_policy_allows_it() {
    let shrinking = concat!(
        r#"{"type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":45.0,"window_minutes":10080,"resets_at":1798322518},"secondary":null,"credits":{"has_credits":true,"unlimited":false,"balance":"12.50"}}}}"#,
        "\n",
        r#"{"type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":48.0,"window_minutes":10080,"resets_at":1798322518},"secondary":null,"credits":{"has_credits":true,"unlimited":false,"balance":"12.40"}}}}"#,
    );
    let hundred = r#"{"type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":100.0,"window_minutes":10080,"resets_at":1798322518},"secondary":null,"credits":{"has_credits":true,"unlimited":false,"balance":"12.50"}}}}"#;

    for lines in [shrinking, hundred] {
        let sandbox = Sandbox::new();
        let kept = sandbox.path("done.txt");
        install_mid_run_codex(&sandbox, lines, &kept);
        let run = sandbox.ork(&[
            "run", "--json", "--harness", "codex", "--model", "gpt-6-sol", "Work.",
        ]);
        assert_eq!(run.code, Some(1), "{}", run.stderr);
        assert!(sandbox.path("stopped").exists());
        assert_eq!(fs::read_to_string(&kept).unwrap(), "partial\n");
        assert!(
            run.stderr.contains("began to spend credits"),
            "{}",
            run.stderr
        );
        let report: Value = serde_json::from_str(&run.stdout).unwrap();
        assert_eq!(report["failure"], "it began to spend credits");
    }

    // With "credits": true in policy.json, the run is not stopped and finishes normally.
    let sandbox = Sandbox::new();
    let kept = sandbox.path("done.txt");
    install_mid_run_codex(&sandbox, hundred, &kept);
    write_policy(
        &sandbox,
        &json!({
            sandbox.path("").to_str().unwrap(): [{ "harness": "codex", "credits": true }]
        }),
    );
    let run = sandbox.ork(&["run", "--harness", "codex", "--model", "gpt-6-sol", "Work."]);
    assert_eq!(
        (run.code, run.stdout.as_str()),
        (Some(0), "Working.\n\nANSWER\n")
    );
    assert!(!sandbox.path("stopped").exists());
}

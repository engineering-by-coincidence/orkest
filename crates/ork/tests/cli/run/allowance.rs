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
fn only_the_used_account_is_refreshed_when_due_and_unknown_refuses_nothing() {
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

    let count = |file: &str| {
        fs::read_to_string(sandbox.user_home().join(file))
            .unwrap_or_default()
            .lines()
            .count()
    };
    assert_eq!(
        (
            count("claude-calls"),
            count("codex-calls"),
            count("agy-calls")
        ),
        (1, 1, 1)
    );

    // Fresh cache: running codex asks nobody.
    let fresh = sandbox.ork(&["run", "--harness", "codex", "--model", "gpt-6-sol", "Go."]);
    assert_eq!(fresh.code, Some(0), "{}", fresh.stderr);
    assert_eq!(
        (
            count("claude-calls"),
            count("codex-calls"),
            count("agy-calls")
        ),
        (1, 1, 1)
    );

    // Mark every saved reading due; running codex refreshes only codex and keeps all four saved.
    change_saved(&sandbox, |saved| {
        for entry in saved.as_array_mut().unwrap() {
            entry["tried"] = json!(0);
        }
    });
    let refreshed = sandbox.ork(&["run", "--harness", "codex", "--model", "gpt-6-sol", "Go."]);
    assert_eq!(refreshed.code, Some(0), "{}", refreshed.stderr);
    assert_eq!(
        (
            count("claude-calls"),
            count("codex-calls"),
            count("agy-calls")
        ),
        (1, 2, 1)
    );
    let saved: Value =
        serde_json::from_slice(&fs::read(sandbox.ork_home().join("quota/readings.json")).unwrap())
            .unwrap();
    assert_eq!(saved.as_array().unwrap().len(), 4);

    // When asking fails on a due account, what is not known refuses nothing.
    change_saved(&sandbox, |saved| saved[0]["tried"] = json!(0));
    install(&sandbox, "claude", &print(WORKERS[0].2));
    let unknown = sandbox.ork(&[
        "run", "--harness", "claude-code", "--model", "claude-fable-5", "Go.",
    ]);
    assert_eq!(
        (unknown.code, unknown.stdout.as_str()),
        (Some(0), "ANSWER\n")
    );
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

    // Reset in the past does not refuse.
    change_saved(&sandbox, |saved| {
        saved[0]["usage"]["pools"][0]["windows"][0]["resets"] = json!(now - 5);
    });
    let past_reset = sandbox.ork(&[
        "consult", "--harness", "antigravity", "--model", "gemini-4-carbon-high", "Why?",
    ]);
    assert_eq!(
        (past_reset.code, past_reset.stdout.as_str()),
        (Some(0), "ANSWER\n")
    );

    // Kiro with zero credits left is refused.
    let zero_kiro = json!({"jsonrpc":"2.0","id":2,"result":{"success":true,"data":{
        "planName":"Starter", "billingCycleReset":"2028-04-01",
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
    assert!(
        kiro_refused.stderr.contains("resets in "),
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
    let script = format!(
        "[ \"$ORK_RUN\" = quota ] && exit 1\n\
         /bin/cat > /dev/null\n\
         echo partial > '{}'\n\
         /bin/mkdir -p '{}'\n\
         {}\n\
         /bin/cat <<'ROLLOUT' > '{}'\n{rollout_lines}\nROLLOUT\n\
         trap 'echo > \"{}\"; exit 1' INT\n\
         i=0; while [ $((i += 1)) -le 60 ]; do /bin/sleep 0.05; done\n\
         {}",
        kept_file.display(),
        rollout_dir.display(),
        print(start),
        rollout.display(),
        stopped.display(),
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

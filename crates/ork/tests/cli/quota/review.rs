//! Review points: clamped windows, JSON decimals, text formatting, pace notes, ages and sign-in hints.

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::{change_saved, claude, codex, kiro, login, read};
use crate::support::Sandbox;

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is after 1970")
        .as_secs()
}

#[test]
fn windows_over_hundred_percent_count_as_zero_left_while_non_numbers_are_dropped() {
    let sandbox = Sandbox::new();
    claude(
        &sandbox,
        "Current session: 120% used\nCurrent week (all models): -4% used\nCurrent week (Opus): many% used",
    );
    codex(
        &sandbox,
        &json!({"rateLimits":{
            "limitId":"codex",
            "primary":{"usedPercent":105,"windowDurationMins":10080,"resetsAt":now_secs() + 500_000},
            "secondary":{"usedPercent":"invalid","windowDurationMins":300}
        }}),
    );
    let agy_payload = json!({"status":"SUCCESS","command":{"data":{"groups":[{
        "name":"Group Blue",
        "buckets":[
            {"window":"weekly","remaining_fraction":-0.25,"reset_time":"2028-03-04T12:30:00Z"},
            {"window":"5h","remaining_fraction":"none"}
        ]
    }]}}});
    sandbox.script("bin/agy", &format!("printf '%s\\n' '{agy_payload}'"));

    let value = read(&sandbox, &[]);
    let accounts = value["accounts"].as_array().unwrap();
    assert_eq!(accounts[0]["pools"].as_array().unwrap().len(), 1);
    assert_eq!(accounts[0]["pools"][0]["windows"][0]["left"], 0.0);
    assert_eq!(accounts[0]["pools"][0]["windows"][1]["left"], 100.0);
    assert_eq!(
        accounts[1]["pools"][0]["windows"].as_array().unwrap().len(),
        1
    );
    assert_eq!(accounts[1]["pools"][0]["windows"][0]["left"], 0.0);
    assert!(
        accounts[1]["pools"][0]["windows"][0]["pace"]
            .as_f64()
            .unwrap()
            <= -10.0
    );
    assert_eq!(
        accounts[2]["pools"][0]["windows"].as_array().unwrap().len(),
        1
    );
    assert_eq!(accounts[2]["pools"][0]["windows"][0]["left"], 0.0);

    let text = sandbox.ork(&["quota", "--cached"]).stdout;
    for line in text.lines() {
        if line.contains("used up") {
            assert!(
                !line.contains("runs out early") && !line.contains("expire unused"),
                "used-up row should omit pace words: {line}"
            );
        }
    }
    assert_eq!(text.matches("used up").count(), 3, "{text}");
    assert!(text.contains("100% left"), "{text}");
}

#[test]
fn json_rounds_window_left_and_pace_to_one_decimal_while_text_uses_whole_percents() {
    let sandbox = Sandbox::new();
    let now = now_secs();
    codex(
        &sandbox,
        &json!({"rateLimits":{
            "limitId":"codex",
            "primary":{"usedPercent":81.56,"windowDurationMins":10080,"resetsAt":now + 123_456},
            "credits":{"hasCredits":true,"unlimited":false,"balance":"7.5"}
        }}),
    );
    let agy_payload = json!({"status":"SUCCESS","command":{"data":{"groups":[{
        "name":"Group Blue",
        "buckets":[{"window":"5h","remaining_fraction":0.1844}]
    }]}}});
    sandbox.script("bin/agy", &format!("printf '%s\\n' '{agy_payload}'"));

    let run = sandbox.ork(&["quota", "--json"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let parsed: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!(
        parsed["accounts"][0]["pools"][0]["windows"][0]["left"],
        18.4
    );
    assert_eq!(
        parsed["accounts"][1]["pools"][0]["windows"][0]["left"],
        18.4
    );

    // Inspect raw JSON text so floating-point noise like 18.400000000000002 cannot hide.
    for line in run.stdout.lines() {
        let trimmed = line.trim().trim_end_matches(',');
        for key in ["\"left\": ", "\"pace\": "] {
            if let Some(number) = trimmed.strip_prefix(key)
                && number != "null"
                && !trimmed.contains("7.5")
                && let Some((_, decimals)) = number.split_once('.')
            {
                assert!(decimals.len() <= 1, "more than one decimal in JSON: {line}");
            }
        }
    }

    let text = sandbox.ork(&["quota", "--cached"]).stdout;
    assert!(text.contains("18% left"), "{text}");
    assert!(!text.contains("18.4% left"), "{text}");
    assert!(text.contains("7.50 left"), "{text}");
}

#[test]
fn pace_words_report_running_out_early_and_expiring_unused_only_in_the_last_fifth() {
    let sandbox = Sandbox::new();
    let now = now_secs();
    let week = 604_800u64;
    codex(
        &sandbox,
        &json!({"rateLimitsByLimitId":{
            "codex":{
                "planType":"pro",
                "primary":{"usedPercent":50,"windowDurationMins":10080,"resetsAt":now + week * 9 / 10},
                "secondary":{"usedPercent":45,"windowDurationMins":10080,"resetsAt":now + week / 10}
            },
            "plenty":{
                "limitName":"Plenty",
                "primary":{"usedPercent":20,"windowDurationMins":10080,"resetsAt":now + week / 2},
                "secondary":{"usedPercent":80,"windowDurationMins":10080,"resetsAt":now + week / 10}
            }
        }}),
    );
    let value = read(&sandbox, &[]);
    assert!(value["accounts"][0]["pools"][0]["windows"][0]["pace"].is_number());
    assert!(value["accounts"][0]["pools"][0]["windows"][1]["pace"].is_number());
    assert!(value["accounts"][0]["pools"][1]["windows"][0]["pace"].is_number());
    assert!(value["accounts"][0]["pools"][1]["windows"][1]["pace"].is_number());

    let text = sandbox.ork(&["quota", "--cached"]).stdout;
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 4, "{text}");
    assert!(
        lines[0].contains("runs out early at this pace"),
        "{}",
        lines[0]
    );
    assert!(lines[1].contains("50% will expire unused"), "{}", lines[1]);
    assert!(
        !lines[2].contains("expire unused") && !lines[2].contains("runs out early"),
        "{}",
        lines[2]
    );
    assert!(
        !lines[3].contains("expire unused") && !lines[3].contains("runs out early"),
        "{}",
        lines[3]
    );
}

#[test]
fn unknown_reset_has_an_empty_cell_and_age_appears_on_the_first_row_after_one_minute() {
    let sandbox = Sandbox::new();
    claude(
        &sandbox,
        "Current session: 24% used\nCurrent week (all models): 36% used",
    );
    kiro(&sandbox, false);
    read(&sandbox, &[]);

    let fresh = sandbox.ork(&["quota", "--cached"]).stdout;
    assert!(!fresh.contains("unknown"), "{fresh}");
    assert!(!fresh.contains("ago"), "{fresh}");
    let first_line = fresh.lines().next().unwrap();
    assert!(first_line.ends_with("76% left"), "{first_line}");

    let current = now_secs();
    change_saved(&sandbox, |saved| {
        saved[0]["read"] = json!(current - 30);
        saved[1]["read"] = json!(current - 180);
    });
    let under_minute = sandbox.ork(&["quota", "--cached"]).stdout;
    let under_lines: Vec<_> = under_minute.lines().collect();
    assert!(!under_lines[0].contains("ago"), "{}", under_lines[0]);
    assert!(under_lines[2].ends_with("3m ago"), "{}", under_lines[2]);

    let current = now_secs();
    change_saved(&sandbox, |saved| {
        saved[0]["read"] = json!(current - 180);
    });
    let aged = sandbox.ork(&["quota", "--cached"]).stdout;
    let aged_lines: Vec<_> = aged.lines().collect();
    assert!(aged_lines[0].ends_with("3m ago"), "{}", aged_lines[0]);
    assert!(!aged_lines[1].contains("ago"), "{}", aged_lines[1]);
}

#[test]
fn accounts_that_could_not_be_asked_tell_the_user_to_sign_in_with_their_cli() {
    let sandbox = Sandbox::new();
    login(&sandbox, ".claude");
    sandbox.script(
        "bin/claude",
        r#"echo '{"is_error":false,"result":"Total cost: $0.00"}'"#,
    );
    codex(&sandbox, &json!({}));
    sandbox.script("bin/agy", "exit 1");
    sandbox.script(
        "bin/kiro-cli",
        r#"while read -r line; do
    case "$line" in
    *'"initialize"'*) echo '{"jsonrpc":"2.0","id":1,"result":{}}' ;;
    *'"_kiro/account/getUsage"'*) echo '{"jsonrpc":"2.0","id":2,"result":{"success":false}}' ;;
    esac
done"#,
    );

    let value = read(&sandbox, &[]);
    let accounts = value["accounts"].as_array().unwrap();
    assert_eq!(
        accounts[0]["problem"],
        "said: nothing about its subscription quota; sign in with claude"
    );
    assert_eq!(
        accounts[1]["problem"],
        "said: nothing about its quota; sign in with codex"
    );
    assert_eq!(
        accounts[2]["problem"],
        "said: nothing about why; sign in with agy"
    );
    assert_eq!(
        accounts[3]["problem"],
        "said: nothing about its quota; sign in with kiro-cli"
    );

    let text = sandbox.ork(&["quota", "--cached"]).stdout;
    for cli in [
        "sign in with claude", "sign in with codex", "sign in with agy", "sign in with kiro-cli",
    ] {
        assert!(text.contains(cli), "missing `{cli}` in:\n{text}");
    }
}

//! Balance breakdown parts, `OpenRouter` spend, Codex banked resets, and pre-upgrade cache files.

use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::{codex, read, report};
use crate::support::Sandbox;

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is after 1970")
        .as_secs()
}

fn kiro_with_parts(sandbox: &Sandbox, payload: &Value) {
    let response = json!({"jsonrpc":"2.0","id":2,"result":{"success":true,"data":payload}});
    sandbox.script(
        "bin/kiro-cli",
        &format!(
            r#"
while read -r line; do
    case "$line" in
    *'"initialize"'*) echo '{{"jsonrpc":"2.0","id":1,"result":{{}}}}' ;;
    *'"_kiro/account/getUsage"'*) printf '%s\n' '{response}' ;;
    esac
done
"#
        ),
    );
}

#[test]
fn kiro_parts_order_by_expiry_keep_zero_in_json_hide_zero_in_text_and_sum_into_left() {
    let sandbox = Sandbox::new();
    kiro_with_parts(
        &sandbox,
        &json!({
            "planName": "Pro",
            "billingCycleReset": "2028-04-01",
            "usageBreakdowns": [{"resourceType": "CREDIT", "hasLimit": true, "limit": 100.0, "used": 20.0}],
            "bonusCredits": [
                {"name": "Seasonal bonus", "total": 5000.0, "used": 0.36, "daysUntilExpiry": 39},
                {"name": "Used trial", "total": 50.0, "used": 50.0, "daysUntilExpiry": 12},
                {"name": "Expired trial", "total": 200.0, "used": 0.0, "daysUntilExpiry": -2}
            ],
            "addOnCredits": [
                {"name": "Permanent pack", "total": 40.0, "used": 10.0}
            ]
        }),
    );

    let value = read(&sandbox, &[]);
    let kiro = &value["accounts"][0];
    assert_eq!(kiro["banked_resets"], Value::Null);
    let credits = &kiro["credits"];
    assert_eq!(credits["left"], 5109.64);
    assert_eq!(credits["spent"], Value::Null);
    assert_eq!(credits["spent_month"], Value::Null);

    let parts = credits["parts"].as_array().unwrap();
    let names: Vec<_> = parts.iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "Used trial", "Seasonal bonus", "Monthly plan", "Permanent pack"
        ]
    );
    assert_eq!(parts[0]["left"], 0.0);
    assert!(parts[0]["expires"].as_u64().unwrap() < parts[1]["expires"].as_u64().unwrap());
    assert_eq!(parts[1]["left"], 4999.64);
    assert_eq!(parts[2]["left"], 80.0);
    assert_eq!(parts[2]["expires"], Value::Null);
    assert_eq!(parts[3]["left"], 30.0);
    assert_eq!(parts[3]["expires"], Value::Null);

    let text = sandbox.ork(&["quota", "--cached"]).stdout;
    assert_kiro_parts_text(&text);
}

fn assert_kiro_parts_text(text: &str) {
    for excluded in ["Used trial", "Expired trial"] {
        assert!(!text.contains(excluded), "{text}");
    }
    let lines: Vec<_> = text.lines().collect();
    let expected: &[&[&str]] = &[
        &["credits", "5109.64 left"],
        &["Seasonal bonus", "4999.64 left", "expires in 39d"],
        &["Monthly plan", "80.00 left"],
        &["Permanent pack", "30.00 left"],
    ];
    assert_eq!(lines.len(), expected.len(), "{text}");
    for (line, needles) in lines.into_iter().zip(expected) {
        for needle in *needles {
            assert!(line.contains(needle), "expected `{needle}` in `{line}`");
        }
    }
}

#[test]
fn codex_banked_resets_appear_in_json_and_on_their_own_text_line_when_positive() {
    let sandbox = Sandbox::new();
    codex(
        &sandbox,
        &json!({
            "rateLimits": {
                "limitId": "codex",
                "planType": "pro",
                "primary": {"usedPercent": 35, "windowDurationMins": 10080, "resetsAt": now_secs() + 300_000},
                "credits": {"hasCredits": true, "unlimited": false, "balance": "25.00"}
            },
            "rateLimitResetCredits": {"availableCount": 2, "credits": []}
        }),
    );

    let value = read(&sandbox, &[]);
    let account = &value["accounts"][0];
    assert_eq!(account["banked_resets"], 2);
    assert_eq!(account["credits"]["parts"], json!([]));
    assert_eq!(account["credits"]["spent"], Value::Null);
    assert_eq!(account["credits"]["spent_month"], Value::Null);

    let text = sandbox.ork(&["quota", "--cached"]).stdout;
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    assert!(lines[2].contains("2 banked resets"), "{text}");

    // Zero banked resets stay 0 in JSON and produce no extra text line.
    codex(
        &sandbox,
        &json!({
            "rateLimits": {
                "limitId": "codex",
                "primary": {"usedPercent": 35, "windowDurationMins": 10080}
            },
            "rateLimitResetCredits": {"availableCount": 0}
        }),
    );
    let zero_json = read(&sandbox, &["--refresh"]);
    assert_eq!(zero_json["accounts"][0]["banked_resets"], 0);
    let zero_text = sandbox.ork(&["quota", "--cached"]).stdout;
    assert!(!zero_text.contains("banked reset"), "{zero_text}");
}

#[test]
fn saved_readings_from_before_parts_spend_and_banked_resets_read_without_error() {
    let sandbox = Sandbox::new();
    sandbox.script("bin/codex", "echo should-not-run >&2; exit 1");
    sandbox.script("bin/kiro-cli", "echo should-not-run >&2; exit 1");

    let codex_home = sandbox.user_home().join(".codex");
    let kiro_home = sandbox.user_home().join(".kiro");
    let now = now_secs();
    let quota_dir = sandbox.ork_home().join("quota");
    fs::create_dir_all(&quota_dir).unwrap();
    let old_saved = json!([
        {
            "account": {"harness": "codex", "account": codex_home, "name": "Codex"},
            "tried": now - 20,
            "read": now - 20,
            "problem": null,
            "usage": {
                "plan": "pro",
                "pools": [{"name": null, "windows": [{"name": "weekly", "minutes": 10080, "left": 60.0, "resets": now + 100_000}]}],
                "credits": {"left": 15.0, "currency": null, "unlimited": false, "resets": null}
            }
        },
        {
            "account": {"harness": "kiro", "account": kiro_home, "name": "Kiro"},
            "tried": now - 20,
            "read": now - 20,
            "problem": null,
            "usage": {
                "plan": "Pro",
                "pools": [],
                "credits": {"left": 80.0, "currency": null, "unlimited": false, "resets": now + 200_000}
            }
        }
    ]);
    fs::write(
        quota_dir.join("readings.json"),
        serde_json::to_vec(&old_saved).unwrap(),
    )
    .unwrap();

    let run = sandbox.ork(&["quota", "--json"]);
    let parsed = report(&run);
    let accounts = parsed["accounts"].as_array().unwrap();
    assert_eq!(accounts.len(), 2);
    for acc in accounts {
        assert_eq!(acc["problem"], Value::Null);
        assert_eq!(acc["banked_resets"], Value::Null);
        assert_eq!(acc["credits"]["parts"], json!([]));
        assert_eq!(acc["credits"]["spent"], Value::Null);
        assert_eq!(acc["credits"]["spent_month"], Value::Null);
    }
}

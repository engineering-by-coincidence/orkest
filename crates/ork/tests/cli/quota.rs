//! Quota collection with private homes and stand-in CLIs only.

mod openrouter;
mod parts;
mod review;

use std::fs;
use std::os::unix::fs::PermissionsExt;

use serde_json::{Value, json};

use crate::support::{Run, Sandbox, wait_until};

const SESSION: &str = "Current session: 24% used · 2h of 5h · resets Jan 2 at 9:15pm (UTC)\nCurrent week (all models): 36% used\nCurrent week (Opus): 18% used";

pub(super) fn login(sandbox: &Sandbox, home: &str) {
    fs::create_dir_all(sandbox.user_home().join(home)).expect("the test fixture is valid");
    let file = if home == ".claude" {
        ".claude.json".to_owned()
    } else {
        format!("{home}/.claude.json")
    };
    fs::write(
        sandbox.user_home().join(file),
        r#"{"oauthAccount":{"plan":"made-up"}}"#,
    )
    .expect("the test fixture is valid");
}

pub(super) fn claude(sandbox: &Sandbox, text: &str) {
    login(sandbox, ".claude");
    let value = json!({"is_error": false, "result": text});
    let script = format!(
        r#"
[ "$*" = '-p /usage --output-format json --no-session-persistence --strict-mcp-config --mcp-config {{"mcpServers":{{}}}} --setting-sources  --settings {{"disableAllHooks":true}}' ] || exit 1
[ "$TZ" = UTC ] || exit 2
[ -n "$ORK_RUN" ] || exit 3
[ -z "$CLAUDECODE$CLAUDE_CODE_SESSION_ID$CODEX_THREAD_ID$ANTIGRAVITY_CSRF_TOKEN$ANTHROPIC_API_KEY$CLAUDE_CODE_OAUTH_TOKEN" ] || exit 4
read -r unwanted && exit 5
echo called >> "$HOME/claude-calls"
echo "$CLAUDE_CONFIG_DIR" >> "$HOME/claude-homes"
printf '%s\n' '{value}'
"#
    );
    sandbox.script("bin/claude", &script);
}

pub(super) fn codex(sandbox: &Sandbox, limits: &Value) {
    let response = json!({"id": 2, "result": limits});
    let script = format!(
        r#"
[ "$*" = 'app-server --stdio' ] || exit 1
[ -n "$ORK_RUN" ] || exit 2
echo called >> "$HOME/codex-calls"
while read -r line; do
    case "$line" in
    *'"initialize"'*) echo '{{"id":1,"result":{{}}}}' ;;
    *'"account/rateLimits/read"'*)
        echo '{{"id":2,"method":"notice","params":{{}}}}'
        printf '%s\n' '{response}' ;;
    esac
done
"#
    );
    sandbox.script("bin/codex", &script);
}

pub(super) fn agy(sandbox: &Sandbox) {
    let value = json!({"status":"SUCCESS","command":{"data":{"groups":[{
        "name":"Group Blue","buckets":[
            {"window":"weekly","remaining_fraction":0.65,"reset_time":"2028-03-04T12:30:00Z"},
            {"window":"5h","remaining_fraction":0.9},
            {"window":"5h"},
            {"window":"5h","remaining_fraction":1,"disabled":true}
        ]
    }]}}});
    sandbox.script(
        "bin/agy",
        &format!(
            r#"
[ "$*" = '-p /usage --output-format json' ] || exit 1
[ -n "$ORK_RUN" ] || exit 2
echo called >> "$HOME/agy-calls"
printf '%s\n' '{value}'
"#
        ),
    );
}

pub(super) fn kiro(sandbox: &Sandbox, unlimited: bool) {
    let value = json!({"jsonrpc":"2.0","id":2,"result":{"success":true,"data":{
        "planName":"Example Plan", "billingCycleReset":"2028-04-01",
        "usageBreakdowns":[{"resourceType":"CREDIT","hasLimit":!unlimited,"limit":100,"used":20}],
        "bonusCredits":[{"total":40,"used":10,"daysUntilExpiry":0},{"total":900,"used":0,"daysUntilExpiry":-1}],
        "addOnCredits":[{"total":10,"used":2.5,"daysUntilExpiry":5}]
    }}});
    sandbox.script(
        "bin/kiro-cli",
        &format!(
            r#"
[ "$*" = 'acp --agent-engine=v3 --workspace-trust=untrusted' ] || exit 1
[ -n "$ORK_RUN" ] || exit 2
[ "$PWD" = "$KIRO_AGENT_CONFIG_DIR" ] || exit 3
[ -z "$(/bin/ls -A "$PWD")" ] || exit 4
echo "$PWD" > "$HOME/kiro-directory"
while read -r line; do
    case "$line" in *'"jsonrpc":"2.0"'*) ;; *) exit 5;; esac
    case "$line" in
    *'"initialize"'*) echo '{{"jsonrpc":"2.0","id":1,"result":{{}}}}' ;;
    *'"_kiro/account/getUsage"'*) printf '%s\n' '{value}' ;;
    esac
done
"#
        ),
    );
}

pub(super) fn report(run: &Run) -> Value {
    assert_eq!(run.code, Some(0), "{}\n{}", run.stdout, run.stderr);
    serde_json::from_str(&run.stdout).expect("the test fixture is valid")
}

pub(super) fn read(sandbox: &Sandbox, arguments: &[&str]) -> Value {
    report(&sandbox.ork(&[&["quota", "--json"], arguments].concat()))
}

fn calls(sandbox: &Sandbox, cli: &str) -> usize {
    fs::read_to_string(sandbox.user_home().join(format!("{cli}-calls")))
        .unwrap_or_default()
        .lines()
        .count()
}

pub(super) fn change_saved(sandbox: &Sandbox, change: impl FnOnce(&mut Value)) {
    let path = sandbox.ork_home().join("quota/readings.json");
    let mut value = serde_json::from_slice(&fs::read(&path).expect("the test fixture is valid"))
        .expect("the test fixture is valid");
    change(&mut value);
    fs::write(
        path,
        serde_json::to_vec(&value).expect("the test fixture is valid"),
    )
    .expect("the test fixture is valid");
}

#[test]
fn each_harness_reports_its_numbers() {
    let sandbox = Sandbox::new();
    claude(&sandbox, SESSION);
    codex(
        &sandbox,
        &json!({"rateLimitsByLimitId":{
            "codex":{"planType":"pro","primary":{"usedPercent":45,"windowDurationMins":10080,"resetsAt":1_900_000_000u64},
                "secondary":null,"credits":{"hasCredits":true,"unlimited":false,"balance":"123.25"}},
            "special":{"limitName":"Example pool","primary":null,"secondary":{"usedPercent":10,"windowDurationMins":300}}
        }}),
    );
    agy(&sandbox);
    kiro(&sandbox, false);
    sandbox.script("bin/opencode", "echo should-not-run >&2; exit 1");
    let value = read(&sandbox, &[]);
    let accounts = value["accounts"].as_array().unwrap();
    assert_eq!(accounts.len(), 4);
    for account in accounts {
        assert_eq!(account["problem"], Value::Null, "{account}");
    }
    check_claude(&accounts[0]);
    check_codex_and_others(accounts);
    let directory = fs::read_to_string(sandbox.user_home().join("kiro-directory")).unwrap();
    assert!(!std::path::Path::new(directory.trim()).exists());
}

fn check_codex_and_others(accounts: &[Value]) {
    let at = |index: usize, path: &str| {
        accounts
            .get(index)
            .and_then(|account| account.pointer(path))
            .expect("the reading has this field")
    };
    assert_eq!(at(1, "/plan"), "pro");
    assert_eq!(at(1, "/pools/0/windows/0/left"), 55.0);
    assert!(at(1, "/pools/0/windows/0/pace").is_number());
    assert_eq!(at(1, "/pools/1/name"), "Example pool");
    assert_eq!(at(1, "/credits/left"), 123.25);
    assert_eq!(at(1, "/credits/currency"), &Value::Null);
    assert_eq!(
        at(2, "/pools/0/windows")
            .as_array()
            .expect("windows is an array")
            .len(),
        2
    );
    assert_eq!(at(2, "/pools/0/windows/0/left"), 65.0);
    assert_eq!(at(2, "/pools/0/windows/0/resets"), 1_835_785_800u64);
    assert_eq!(at(3, "/credits/left"), 117.5);
    assert_eq!(at(3, "/credits/currency"), &Value::Null);
    assert_eq!(at(3, "/credits/resets"), 1_838_160_000u64);
}

fn check_claude(claude: &Value) {
    assert_eq!(
        claude
            .pointer("/harness")
            .expect("the reading has this field"),
        "claude-code"
    );
    assert_eq!(
        claude.pointer("/plan").expect("the reading has this field"),
        &Value::Null
    );
    assert_eq!(
        claude
            .pointer("/pools/0/name")
            .expect("the reading has this field"),
        &Value::Null
    );
    assert_eq!(
        claude
            .pointer("/pools/0/windows/0/left")
            .expect("the reading has this field"),
        76.0
    );
    assert_eq!(
        claude
            .pointer("/pools/0/windows/0/pace")
            .expect("the reading has this field"),
        &Value::Null
    );
    assert_eq!(
        claude
            .pointer("/pools/1/name")
            .expect("the reading has this field"),
        "Opus"
    );
}

#[test]
fn cache_refresh_and_cached_modes_control_calls() {
    let sandbox = Sandbox::new();
    claude(&sandbox, "Current session: 24% used");
    let unknown = read(&sandbox, &["--cached"]);
    assert_eq!(unknown["accounts"][0]["read"], Value::Null);
    assert_eq!(calls(&sandbox, "claude"), 0);
    assert!(!sandbox.ork_home().exists());
    let first = read(&sandbox, &[]);
    assert_eq!(read(&sandbox, &[]), first);
    assert_eq!(read(&sandbox, &["--cached"]), first);
    assert_eq!(calls(&sandbox, "claude"), 1);
    read(&sandbox, &["--refresh"]);
    assert_eq!(calls(&sandbox, "claude"), 2);
    assert_eq!(
        sandbox.ork(&["quota", "--cached", "--refresh"]).code,
        Some(2)
    );
}

#[test]
fn a_failed_try_keeps_the_old_reading_and_is_not_retried_immediately() {
    let sandbox = Sandbox::new();
    claude(&sandbox, "Current session: 24% used");
    let first = read(&sandbox, &[]);
    sandbox.script(
        "bin/claude",
        "echo failed >> \"$HOME/claude-calls\"; echo 'offline' >&2; exit 1",
    );
    let failed = read(&sandbox, &["--refresh"]);
    for key in ["read", "pools"] {
        assert_eq!(failed["accounts"][0][key], first["accounts"][0][key]);
    }
    assert!(
        failed["accounts"][0]["problem"]
            .as_str()
            .unwrap()
            .contains("offline")
    );
    assert_eq!(read(&sandbox, &[]), failed);
    assert_eq!(calls(&sandbox, "claude"), 2);
    let text = sandbox.ork(&["quota", "--cached"]).stdout;
    assert!(text.contains("76% left"), "{text}");
    assert!(text.contains("offline"), "{text}");
}

#[test]
fn concurrent_callers_wait_and_ask_once() {
    let sandbox = Sandbox::new();
    claude(&sandbox, "Current session: 24% used");
    let script = fs::read_to_string(sandbox.path("bin/claude")).unwrap();
    sandbox.script(
        "bin/claude",
        &format!("echo started > \"$HOME/started\"\n/bin/sleep 0.2\n{script}"),
    );
    let first = sandbox.prepare(&["quota", "--json"]).start();
    wait_until("the first probe", || {
        sandbox.user_home().join("started").exists()
    });
    let second = sandbox.prepare(&["quota", "--json"]).start();
    assert_eq!(report(&first.finish()), report(&second.finish()));
    assert_eq!(calls(&sandbox, "claude"), 1);
}

#[test]
fn a_reset_permits_a_new_try_after_one_minute() {
    let sandbox = Sandbox::new();
    claude(&sandbox, "Current session: 24% used");
    read(&sandbox, &[]);
    change_saved(&sandbox, |saved| {
        let now = saved[0]["read"].as_u64().unwrap();
        saved[0]["tried"] = json!(now - 61);
        saved[0]["read"] = json!(now - 100);
        saved[0]["usage"]["pools"][0]["windows"][0]["resets"] = json!(now - 10);
    });
    read(&sandbox, &[]);
    assert_eq!(calls(&sandbox, "claude"), 2);
}

#[test]
fn antigravity_waits_ten_minutes_unless_a_window_reset() {
    let sandbox = Sandbox::new();
    agy(&sandbox);
    read(&sandbox, &[]);
    change_saved(&sandbox, |saved| {
        let now = saved[0]["read"].as_u64().unwrap();
        saved[0]["tried"] = json!(now - 240);
    });
    read(&sandbox, &[]);
    assert_eq!(calls(&sandbox, "agy"), 1);
    change_saved(&sandbox, |saved| {
        let now = saved[0]["read"].as_u64().unwrap();
        saved[0]["tried"] = json!(now - 601);
    });
    read(&sandbox, &[]);
    assert_eq!(calls(&sandbox, "agy"), 2);
}

#[test]
fn an_unwritable_store_does_not_hide_the_answer() {
    let sandbox = Sandbox::new();
    claude(&sandbox, "Current session: 24% used");
    fs::create_dir_all(sandbox.ork_home()).unwrap();
    fs::write(sandbox.ork_home().join("quota"), "not a directory").unwrap();
    let run = sandbox.ork(&["quota", "--json"]);
    assert!(run.stderr.contains("quota cache"));
    assert_eq!(
        report(&run)["accounts"][0]["pools"][0]["windows"][0]["left"],
        76.0
    );
}

#[test]
fn a_read_only_cache_still_allows_an_answer() {
    let sandbox = Sandbox::new();
    claude(&sandbox, "Current session: 24% used");
    read(&sandbox, &[]);
    let directory = sandbox.ork_home().join("quota");
    fs::set_permissions(&directory, PermissionsExt::from_mode(0o500)).unwrap();
    let run = sandbox.ork(&["quota", "--json", "--refresh"]);
    fs::set_permissions(&directory, PermissionsExt::from_mode(0o700)).unwrap();
    assert_eq!(report(&run)["accounts"][0]["problem"], Value::Null);
    assert_eq!(calls(&sandbox, "claude"), 2);
}

#[test]
fn unsigned_homes_are_omitted_and_costs_are_a_problem() {
    let sandbox = Sandbox::new();
    claude(&sandbox, "Estimated cost: $0.00");
    fs::create_dir_all(sandbox.user_home().join(".claude-unused/projects")).unwrap();
    let value = read(&sandbox, &[]);
    assert_eq!(value["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(value["accounts"][0]["read"], Value::Null);
    assert!(
        value["accounts"][0]["problem"]
            .as_str()
            .unwrap()
            .contains("subscription")
    );
    fs::remove_file(sandbox.user_home().join(".claude.json")).unwrap();
    assert_eq!(read(&sandbox, &[]), json!({"accounts":[]}));
}

#[test]
fn two_claude_homes_have_separate_logins_without_session_or_key_overrides() {
    let sandbox = Sandbox::new();
    claude(&sandbox, "Current session: 24% used");
    login(&sandbox, ".claude-second");
    let home = sandbox.user_home().join(".claude");
    let run = sandbox
        .prepare(&["quota", "--json"])
        .env("CLAUDE_CONFIG_DIR", &home)
        .env("CLAUDECODE", "parent")
        .env("CLAUDE_CODE_SESSION_ID", "session")
        .env("CODEX_THREAD_ID", "session")
        .env("ANTIGRAVITY_CSRF_TOKEN", "token")
        .env("ANTHROPIC_API_KEY", "fake")
        .env("CLAUDE_CODE_OAUTH_TOKEN", "fake")
        .input("not the probe's input")
        .run();
    let value = report(&run);
    assert_eq!(value["accounts"].as_array().unwrap().len(), 2);
    assert_eq!(value["accounts"][0]["name"], "Claude Code");
    assert_eq!(value["accounts"][1]["name"], "Claude Code second");
    assert_eq!(value["accounts"][0]["problem"], Value::Null);
    assert_eq!(value["accounts"][1]["problem"], Value::Null);
    let homes = fs::read_to_string(sandbox.user_home().join("claude-homes")).unwrap();
    let homes: Vec<_> = homes.lines().collect();
    assert!(homes.contains(&""));
    assert!(homes.contains(&sandbox.user_home().join(".claude-second").to_str().unwrap()));
}

#[test]
fn invalid_cache_is_empty_and_removed_accounts_are_pruned() {
    let sandbox = Sandbox::new();
    claude(&sandbox, "Current session: 24% used");
    read(&sandbox, &[]);
    let path = sandbox.ork_home().join("quota/readings.json");
    fs::write(&path, "broken JSON").unwrap();
    read(&sandbox, &[]);
    assert_eq!(calls(&sandbox, "claude"), 2);
    fs::remove_file(sandbox.path("bin/claude")).unwrap();
    assert_eq!(read(&sandbox, &[]), json!({"accounts":[]}));
    assert_eq!(fs::read_to_string(path).unwrap(), "[]");
}

#[test]
fn fallback_codex_limits_and_unlimited_credits() {
    let sandbox = Sandbox::new();
    codex(
        &sandbox,
        &json!({"rateLimits": {"limitId":"codex", "primary":null,
        "secondary":{"usedPercent":50,"windowDurationMins":300},
        "credits":{"hasCredits":true,"unlimited":true,"balance":""}}}),
    );
    kiro(&sandbox, true);
    let value = read(&sandbox, &[]);
    assert_eq!(value["accounts"][0]["pools"][0]["windows"][0]["left"], 50.0);
    for account in value["accounts"].as_array().unwrap() {
        assert_eq!(account["credits"]["unlimited"], true);
        assert_eq!(account["credits"]["left"], Value::Null);
    }
    let text = sandbox.ork(&["quota", "--cached"]).stdout;
    assert!(text.contains("unlimited"));
}

#[test]
fn accounts_are_asked_in_parallel() {
    let sandbox = Sandbox::new();
    claude(&sandbox, "Current session: 24% used");
    codex(
        &sandbox,
        &json!({"rateLimits":{"primary":{"usedPercent":10,"windowDurationMins":300}}}),
    );
    for (program, other) in [("claude", "codex"), ("codex", "claude")] {
        let script = fs::read_to_string(sandbox.path(&format!("bin/{program}"))).unwrap();
        let rendezvous = format!(
            r#"
echo started > "$HOME/{program}-started"
i=0
while [ ! -f "$HOME/{other}-started" ]; do
    [ "$i" -lt 50 ] || exit 7
    i=$((i + 1))
    /bin/sleep 0.02
done
"#
        );
        sandbox.script(
            &format!("bin/{program}"),
            &format!("{rendezvous}\n{script}"),
        );
    }
    for account in read(&sandbox, &[])["accounts"].as_array().unwrap() {
        assert_eq!(account["problem"], Value::Null, "{account}");
    }
}

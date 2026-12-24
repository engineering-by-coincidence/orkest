//! `OpenRouter` credit balance through a stand-in curl, checking key isolation and fallbacks.

use std::fs;
use std::path::Path;

use serde_json::json;

use super::{claude, read, report};
use crate::support::Sandbox;

fn curl(sandbox: &Sandbox, body: &str) {
    let script = format!(
        r#"
printf '%s\n' "$@" > "$HOME/curl-args"
/usr/bin/env > "$HOME/curl-env"
/bin/cat > "$HOME/curl-stdin"
printf '%s\n' '{body}'
"#
    );
    sandbox.script("bin/curl", &script);
}

fn write_auth(directory: &Path, key: &str) {
    let opencode = directory.join("opencode");
    fs::create_dir_all(&opencode).expect("the test fixture is valid");
    fs::write(
        opencode.join("auth.json"),
        json!({"openrouter": {"type": "api", "key": key}}).to_string(),
    )
    .expect("the test fixture is valid");
}

#[test]
fn without_a_key_there_is_no_openrouter_account() {
    let sandbox = Sandbox::new();
    curl(
        &sandbox,
        r#"{"data":{"usage":12.25,"usage_monthly":3.4,"limit":null,"limit_remaining":null}}{"data":{"total_credits":50.0,"total_usage":12.25}}"#,
    );
    sandbox.script("bin/opencode", "exit 1");
    assert_eq!(read(&sandbox, &[]), json!({"accounts": []}));
    assert!(!sandbox.user_home().join("curl-args").exists());
}

#[test]
fn openrouter_passes_the_key_only_on_curl_standard_input_and_formats_usd() {
    let sandbox = Sandbox::new();
    let secret = "or-fake-key-only-for-stdin-9182";
    claude(&sandbox, "Current session: 20% used");
    let claude_script = fs::read_to_string(sandbox.path("bin/claude")).unwrap();
    sandbox.script(
        "bin/claude",
        &format!("/usr/bin/env > \"$HOME/claude-env\"\n{claude_script}"),
    );
    curl(
        &sandbox,
        r#"{"data":{"usage":12.25,"usage_monthly":3.4,"limit":null,"limit_remaining":null}}{"data":{"total_credits":50.0,"total_usage":12.25}}"#,
    );

    let json_run = sandbox
        .prepare(&["quota", "--json"])
        .env("OPENROUTER_API_KEY", secret)
        .env("CLAUDE_CODE_SESSION_ID", "caller-session")
        .run();
    let value = report(&json_run);
    let accounts = value["accounts"].as_array().unwrap();
    assert_eq!(accounts.len(), 2);
    let openrouter = &accounts[1];
    assert_eq!(openrouter["harness"], "opencode");
    assert_eq!(openrouter["name"], "OpenRouter");
    assert_eq!(
        openrouter["account"],
        sandbox
            .user_home()
            .join(".local/share/opencode")
            .to_str()
            .unwrap()
    );
    assert_eq!(openrouter["problem"], serde_json::Value::Null);
    assert_eq!(openrouter["banked_resets"], serde_json::Value::Null);
    assert_eq!(
        openrouter["credits"],
        json!({
            "left": 37.75,
            "spent": 12.25,
            "spent_month": 3.4,
            "currency": "USD",
            "unlimited": false,
            "resets": null,
            "parts": [],
        })
    );

    let text_run = sandbox
        .prepare(&["quota", "--cached"])
        .env("OPENROUTER_API_KEY", secret)
        .run();
    assert!(
        text_run
            .stdout
            .contains("OpenRouter   credits  $37.75 left"),
        "{}",
        text_run.stdout
    );
    assert!(
        text_run.stdout.contains("$3.40 spent this month"),
        "{}",
        text_run.stdout
    );

    let saved = fs::read_to_string(sandbox.ork_home().join("quota/readings.json")).unwrap();
    assert_curl_invocation(&sandbox, secret);
    for exposed in [
        &json_run.stdout, &json_run.stderr, &text_run.stdout, &text_run.stderr, &saved,
    ] {
        assert!(
            !exposed.contains(secret),
            "key leaked into output or cache: {exposed}"
        );
    }
}

fn assert_curl_invocation(sandbox: &Sandbox, secret: &str) {
    let read_home = |file| {
        fs::read_to_string(sandbox.user_home().join(file)).expect("the stand-in wrote its capture")
    };
    let captured = read_home("curl-args");
    let arguments: Vec<_> = captured.lines().collect();
    assert_eq!(arguments.first().copied(), Some("--disable"), "{captured}");
    assert_eq!(
        arguments,
        [
            "--disable", "--silent", "--show-error", "--fail", "--max-time", "10", "--proto",
            "=https", "--config", "-",
        ]
    );
    assert!(
        !captured.contains("-L") && !captured.contains("--location"),
        "{captured}"
    );
    assert!(!captured.contains(secret), "{captured}");

    let curl_env = read_home("curl-env");
    assert!(!curl_env.contains(secret), "{curl_env}");
    assert!(!curl_env.contains("OPENROUTER_API_KEY"), "{curl_env}");
    assert!(!curl_env.contains("CLAUDE_CODE_SESSION_ID"), "{curl_env}");

    let claude_env = read_home("claude-env");
    assert!(!claude_env.contains(secret), "{claude_env}");

    let stdin = read_home("curl-stdin");
    assert!(
        stdin.contains("url = \"https://openrouter.ai/api/v1/key\""),
        "{stdin}"
    );
    assert!(
        stdin.contains("url = \"https://openrouter.ai/api/v1/credits\""),
        "{stdin}"
    );
    assert!(
        stdin.contains(&format!("header = \"Authorization: Bearer {secret}\"")),
        "{stdin}"
    );
}

#[test]
fn openrouter_reads_auth_json_from_default_or_xdg_data_home_and_env_key_wins() {
    let sandbox = Sandbox::new();
    curl(
        &sandbox,
        r#"{"data":{"total_credits":20.0,"total_usage":4.5}}"#,
    );

    write_auth(
        &sandbox.user_home().join(".local/share"),
        "from-default-auth",
    );
    let value = read(&sandbox, &[]);
    assert_eq!(value["accounts"][0]["credits"]["left"], 15.5);
    let stdin = fs::read_to_string(sandbox.user_home().join("curl-stdin")).unwrap();
    assert!(stdin.contains("Bearer from-default-auth"), "{stdin}");

    let xdg = sandbox.path("custom-data");
    write_auth(&xdg, "from-xdg-auth");
    let xdg_run = sandbox
        .prepare(&["quota", "--json", "--refresh"])
        .env("XDG_DATA_HOME", &xdg)
        .run();
    assert_eq!(report(&xdg_run)["accounts"][0]["credits"]["left"], 15.5);
    let stdin = fs::read_to_string(sandbox.user_home().join("curl-stdin")).unwrap();
    assert!(stdin.contains("Bearer from-xdg-auth"), "{stdin}");

    let env_run = sandbox
        .prepare(&["quota", "--json", "--refresh"])
        .env("XDG_DATA_HOME", &xdg)
        .env("OPENROUTER_API_KEY", "from-env-override")
        .run();
    assert_eq!(report(&env_run)["accounts"][0]["credits"]["left"], 15.5);
    let stdin = fs::read_to_string(sandbox.user_home().join("curl-stdin")).unwrap();
    assert!(stdin.contains("Bearer from-env-override"), "{stdin}");
}

#[test]
fn missing_curl_is_reported_on_the_openrouter_account() {
    let sandbox = Sandbox::new();
    let run = sandbox
        .prepare(&["quota", "--json"])
        .env("OPENROUTER_API_KEY", "made-up-key")
        .run();
    let value = report(&run);
    assert_eq!(value["accounts"][0]["name"], "OpenRouter");
    assert_eq!(value["accounts"][0]["read"], serde_json::Value::Null);
    assert_eq!(value["accounts"][0]["problem"], "not on your PATH: curl");

    let text = sandbox
        .prepare(&["quota", "--cached"])
        .env("OPENROUTER_API_KEY", "made-up-key")
        .run()
        .stdout;
    assert_eq!(text, "OpenRouter  not on your PATH: curl\n");
}

#[test]
fn openrouter_saved_balance_tracks_key_hash_without_storing_key() {
    let sandbox = Sandbox::new();
    curl(
        &sandbox,
        r#"{"data":{"total_credits":20.0,"total_usage":4.5}}"#,
    );
    let xdg = fs::canonicalize(sandbox.user_home())
        .unwrap()
        .join("alt-data");
    write_auth(&xdg, "secret-key-alpha");
    let expected_account = xdg.join("opencode").display().to_string();

    let first = sandbox
        .prepare(&["quota", "--json"])
        .env("XDG_DATA_HOME", &xdg)
        .run();
    let parsed = report(&first);
    assert_eq!(parsed["accounts"][0]["account"], expected_account);
    assert_eq!(parsed["accounts"][0]["credits"]["left"], 15.5);

    let saved_raw = fs::read_to_string(sandbox.ork_home().join("quota/readings.json")).unwrap();
    assert!(!saved_raw.contains("secret-key-alpha"), "{saved_raw}");
    let saved_json: serde_json::Value = serde_json::from_str(&saved_raw).unwrap();
    let hash_alpha = saved_json[0]["key_hash"].as_str().unwrap();
    assert_eq!(hash_alpha.len(), 16);
    assert!(hash_alpha.chars().all(|ch| ch.is_ascii_hexdigit()));

    write_auth(&xdg, "secret-key-beta");
    curl(
        &sandbox,
        r#"{"data":{"total_credits":30.0,"total_usage":5.0}}"#,
    );
    let cached_beta = sandbox
        .prepare(&["quota", "--json", "--cached"])
        .env("XDG_DATA_HOME", &xdg)
        .run();
    assert_eq!(
        report(&cached_beta)["accounts"][0]["read"],
        serde_json::Value::Null
    );
    assert_eq!(
        report(&cached_beta)["accounts"][0]["problem"],
        "not read yet"
    );

    let due_beta = sandbox
        .prepare(&["quota", "--json"])
        .env("XDG_DATA_HOME", &xdg)
        .run();
    assert_eq!(report(&due_beta)["accounts"][0]["credits"]["left"], 25.0);
    let saved_beta = fs::read_to_string(sandbox.ork_home().join("quota/readings.json")).unwrap();
    assert!(!saved_beta.contains("secret-key-beta"), "{saved_beta}");
}

#[test]
fn opencode_alternate_home_aligns_launch_policy_and_continuation() {
    let sandbox = Sandbox::new();
    let xdg = fs::canonicalize(sandbox.user_home())
        .unwrap()
        .join("alt-data");
    let expected_account = xdg.join("opencode").display().to_string();
    crate::worker::install(
        &sandbox,
        "opencode",
        &crate::worker::print(crate::worker::WORKERS[3].2),
    );
    let policy_path = sandbox.user_home().join(".config/ork/policy.json");
    fs::create_dir_all(policy_path.parent().unwrap()).unwrap();
    let root = fs::canonicalize(sandbox.path("")).unwrap();
    fs::write(
        &policy_path,
        json!({
            root.to_str().unwrap(): [{ "harness": "opencode", "account": &expected_account }]
        })
        .to_string(),
    )
    .unwrap();

    let ask = [
        "consult",
        "--harness",
        "opencode",
        "--model",
        "openrouter/deepseek/deepseek-v4",
        "Why?",
    ];
    assert_eq!(sandbox.ork(&ask).code, Some(1));

    let allowed = sandbox.prepare(&ask).env("XDG_DATA_HOME", &xdg).run();
    assert_eq!(
        (allowed.code, allowed.stdout.as_str()),
        (Some(0), "ANSWER\n")
    );
    assert!(
        allowed.stderr.contains(&expected_account),
        "{}",
        allowed.stderr
    );
    let has_xdg = |vars: &[String]| {
        vars.iter()
            .any(|v| v.starts_with("XDG_DATA_HOME=") && v.ends_with("/alt-data"))
    };
    assert!(has_xdg(&crate::worker::call(&sandbox).variables));

    let resumed = sandbox.ork(&["consult", "--after", "1", "And?"]);
    assert_eq!(
        (resumed.code, resumed.stdout.as_str()),
        (Some(0), "ANSWER\n")
    );
    assert!(
        resumed.stderr.contains(&expected_account),
        "{}",
        resumed.stderr
    );
    assert!(has_xdg(&crate::worker::call(&sandbox).variables));
}

//! The opt-out belongs to one ork home and applies to every `OpenCode` provider.

use std::fs;

use serde_json::{Value, json};

use super::{ID, Side, window_event};
use crate::harness::{agent, name, prompt, send};
use crate::support::{Run, Sandbox};
use crate::worker::{WORKERS, install, print};

pub(super) fn disable(sandbox: &Sandbox) {
    fs::create_dir_all(sandbox.ork_home()).expect("the ork home can be created");
    fs::write(sandbox.ork_home().join("disable-opencode"), "").expect("the marker can be written");
}

fn refused(run: &Run) {
    assert_eq!(run.code, Some(1), "{}", run.stdout);
    assert!(
        run.stderr.contains("OpenCode is disabled"),
        "{}",
        run.stderr
    );
    assert_eq!(run.stdout, "");
}

#[test]
fn the_marker_blocks_hooks_and_identifiable_callers_before_dispatch() {
    let sandbox = Sandbox::new();
    let custom = sandbox.path("other");
    fs::create_dir(&custom).unwrap();
    fs::write(custom.join("disable-opencode"), "").unwrap();
    let run = |args: &[&str]| sandbox.prepare(args).env("ORK_HOME", &custom);
    refused(&run(&["hook", "opencode"]).run());
    for (key, value) in [
        ("OPENCODE_SESSION_ID", ID),
        ("OPENCODE", "1"),
        ("OPENCODE_TERMINAL", "1"),
        ("AI_AGENT", "opencode"),
        ("ORK_OPENCODE_SOCKET", "/socket"),
    ] {
        refused(&run(&["paths"]).env(key, value).run());
    }
    // Configuration variables and generic agent markers can also belong to another harness.
    let independent = run(&["paths"])
        .env("OPENCODE_CONFIG_DIR", "/config")
        .env("AGENT", "1")
        .env("AI_AGENT", "codex")
        .run();
    assert_eq!(independent.code, Some(0));
    fs::remove_file(custom.join("disable-opencode")).unwrap();
    assert_eq!(run(&["paths"]).env("OPENCODE", "1").run().code, Some(0));
}

#[test]
fn workers_cannot_be_started_or_resumed_once_disabled() {
    let sandbox = Sandbox::new();
    install(&sandbox, "opencode", &print(WORKERS[3].2));
    let question = ["consult", "--harness", "opencode", "--model", "m-1", "Hi"];
    assert_eq!(sandbox.ork(&question).code, Some(0));
    disable(&sandbox);
    sandbox.script("bin/opencode", r#"echo called > "$HOME/called""#);
    refused(&sandbox.ork(&question));
    refused(&sandbox.ork(&["run", "--harness", "opencode", "--model", "m-2", "Go"]));
    refused(&sandbox.ork(&["consult", "--after", "1", "Continue"]));
    assert!(!sandbox.user_home().join("called").exists());
}

#[test]
fn model_discovery_and_quota_skip_opencode_without_probing_it() {
    let sandbox = Sandbox::new();
    disable(&sandbox);
    for program in ["bin/opencode", "bin/curl"] {
        sandbox.script(program, r#"echo called > "$HOME/called""#);
    }
    refused(&sandbox.ork(&["models", "opencode"]));
    let quota = sandbox
        .prepare(&["quota", "--refresh", "--json"])
        .env("OPENROUTER_API_KEY", "test-key")
        .run();
    assert_eq!(quota.code, Some(0), "{}", quota.stderr);
    let report: Value = serde_json::from_str(&quota.stdout).unwrap();
    assert_eq!(report["accounts"], json!([]));
    sandbox.script("bin/agy", "printf 'gemini-high\\tGemini (High)\\n'");
    let models = sandbox.ork(&["models"]);
    assert_eq!(models.code, Some(0), "{}", models.stderr);
    assert_eq!(models.stdout, "antigravity  gemini-high\n");
    assert!(!sandbox.user_home().join("called").exists());
}

#[test]
fn existing_windows_receive_no_new_mail() {
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", "peer", "/"));
    let mut win = Side::start(&sandbox, None);
    win.hook(&window_event(
        "SessionStart",
        ID,
        json!({"source": "startup"}),
    ));
    let to = name(&sandbox, ID);
    disable(&sandbox);
    refused(&sandbox.ork(&["mail", "send", &to, "message"]));
    for target in [to.as_str(), "project"] {
        let send = agent(
            &sandbox,
            "codex",
            "peer",
            &["mail", "send", target, "message"],
        );
        refused(&send.run());
    }
    send(&sandbox, "codex", &prompt("codex", "other", "/"));
    let command = ["mail", "send", "project", "message"];
    let broadcast = agent(&sandbox, "codex", "peer", &command).run();
    assert_eq!(broadcast.code, Some(0), "{}", broadcast.stderr);
    assert_eq!(broadcast.stdout.lines().count(), 1);
    assert!(broadcast.stdout.contains(&name(&sandbox, "other")));
}

#[cfg(target_os = "linux")]
#[test]
fn linux_detects_descendants_even_without_session_variables() {
    let sandbox = Sandbox::new();
    disable(&sandbox);
    let ork = env!("CARGO_BIN_EXE_ork");
    sandbox.script("bin/middle", &format!("'{ork}' paths\nexit $?"));
    let script = sandbox.script("bin/opencode", "middle\nexit $?");
    refused(&sandbox.program(script.to_str().unwrap(), &[]).run());
}

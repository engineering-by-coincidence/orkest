//! A hook must never need the real desktop bus or a program on PATH.
use crate::{harness::event, support::Sandbox};
use serde_json::json;

#[test]
fn disabled_or_unavailable_keyring_leaves_prompt_handling_intact() {
    let s = Sandbox::new();
    let called = s.path("called");
    for binary in ["bin/curl", "bin/secret-tool"] {
        s.script(binary, &format!("echo called > '{}'", called.display()));
    }
    for harness in ["codex", "claude-code"] {
        for (mode, prompt, bus) in [
            ("", "jev: test", false),
            ("marked", "plain", true),
            ("marked", "jev: test", false),
            ("marked", "jev: test", true),
        ] {
            let input = event("UserPromptSubmit", harness, json!({"prompt":prompt}));
            let mut hook = s
                .prepare(&["hook", harness])
                .env("ORK_JEV", mode)
                .env("TYPESAFE_API_KEY", "synthetic-unused-key-38402");
            if bus {
                hook = hook.env(
                    "DBUS_SESSION_BUS_ADDRESS",
                    format!("unix:path={}", s.path("missing").display()),
                );
            }
            let result = hook.input(&input.to_string()).run();
            assert_eq!(result.code, Some(0));
            assert_eq!(result.stderr, "");
            assert!(
                !result.stdout.contains("Optional intent hint")
                    && !result.stdout.contains("synthetic-unused-key-38402")
            );
            if mode.is_empty() {
                assert!(result.stdout.contains("ork"));
            }
        }
    }
    for (name, agent, worker) in [
        ("UserPromptSubmit", "child", false),
        ("UserPromptSubmit", "parent", true),
        ("SessionStart", "parent", false),
    ] {
        let input = event(
            name,
            "parent",
            json!({"agent_id":agent,"prompt":"jev: test"}),
        );
        let hook = s.prepare(&["hook", "codex"]).env("ORK_JEV", "marked").env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}", s.path("missing").display()),
        );
        let hook = if worker {
            hook.env("ORK_RUN", "1")
        } else {
            hook
        };
        assert_eq!(hook.input(&input.to_string()).run().code, Some(0));
    }
    assert!(!called.exists());
}

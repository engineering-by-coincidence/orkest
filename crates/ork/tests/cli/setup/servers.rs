//! The MCP server among those that a harness has already, and what becomes of the previous mailbox.

use std::fs;

use serde_json::{Value, json};

use super::Machine;

#[test]
fn every_harness_gets_a_server_that_answers() {
    let machine = Machine::new();
    machine.write(".claude-work/.claude.json", "{}");
    let run = machine.setup(&[]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    let server = |harness: &str| json!({ "command": machine.ork, "args": ["mcp", harness] });
    let claude = json!({ "mcpServers": { "ork": server("claude-code") } });
    assert_eq!(machine.json(".claude.json"), claude);
    assert_eq!(machine.json(".claude-work/.claude.json"), claude);
    let antigravity = json!({ "mcpServers": { "ork": server("antigravity") } });
    assert_eq!(machine.json(".gemini/config/mcp_config.json"), antigravity);
    let codex = json!({ "ork": server("codex") });
    assert_eq!(machine.json(".codex/servers.json"), codex);

    let ork = machine.ork.to_str().unwrap();
    let ping = r#"{ "jsonrpc": "2.0", "id": 1, "method": "ping" }"#;
    for harness in ["claude-code", "codex", "antigravity"] {
        let server = machine.sandbox.program(ork, &["mcp", harness]);
        let run = server.input(&format!("{ping}\n")).run();
        assert!(run.stdout.contains(r#""result":{}"#), "{}", run.stdout);
    }
}

#[test]
fn the_other_servers_stay_as_they_were() {
    let machine = Machine::new();
    let before = r#"{
  "startups": 12,
  "mcpServers": {
    "other": { "type": "http", "url": "https://example.com/mcp" }
  },
  "projects": {
    "/work": { "mcpServers": {} }
  }
}"#;
    machine.write(".claude.json", before);
    let other = json!({ "other": { "url": "https://example.com/mcp" } });
    machine.write(".codex/servers.json", &other.to_string());
    assert_eq!(machine.setup(&[]).code, Some(0));
    let server = r#",
    "ork": {
      "command": "ORK",
      "args": [
        "mcp",
        "claude-code"
      ]
    }
  },
  "projects""#;
    let server = server.replace("ORK", &machine.ork.display().to_string());
    let after = before.replace("\n  },\n  \"projects\"", &server);
    assert_eq!(machine.read(".claude.json"), after);
    assert_eq!(machine.setup(&["--remove"]).code, Some(0));
    assert_eq!(machine.read(".claude.json"), before);
    assert_eq!(machine.json(".codex/servers.json"), other);
    assert_eq!(machine.json(".gemini/config/mcp_config.json"), json!({}));
}

#[test]
fn a_server_that_starts_another_ork_is_out_of_date() {
    let machine = Machine::new();
    let servers = json!({ "ork": { "command": "/old/ork", "timeout": 9 } });
    let entry = json!({ "mcpServers": servers }).to_string();
    machine.write(".claude.json", &entry);
    machine.write(".gemini/config/mcp_config.json", &entry);
    machine.write(".codex/servers.json", &servers.to_string());
    let check = machine.setup(&["--check"]);
    assert_eq!(check.code, Some(1), "{}", check.stderr);
    let outdated = check.stdout.matches("server  out of date").count();
    assert_eq!(outdated, 3, "{}", check.stdout);

    assert_eq!(machine.setup(&[]).code, Some(0));
    assert_eq!(machine.setup(&["--check"]).code, Some(0));
    let claude = &machine.json(".claude.json")["mcpServers"]["ork"];
    let codex = &machine.json(".codex/servers.json")["ork"];
    for (own, harness) in [(claude, "claude-code"), (codex, "codex")] {
        let expected = json!({ "command": machine.ork, "timeout": 9, "args": ["mcp", harness] });
        assert_eq!(own, &expected);
    }
}

#[test]
fn a_server_that_is_switched_off_is_reported() {
    let machine = Machine::new();
    assert_eq!(machine.setup(&[]).code, Some(0));
    for (file, on, off) in [
        (
            ".codex/servers.json", r#""ork":{"#, r#""ork":{"enabled":false,"#,
        ),
        (
            ".gemini/config/mcp_config.json",
            r#""ork": {"#,
            r#""ork": { "disabled": true,"#,
        ),
    ] {
        let text = machine.read(file);
        assert!(text.contains(on), "{text}");
        machine.write(file, &text.replace(on, off));
    }
    let (setup, check) = (machine.setup(&[]), machine.setup(&["--check"]));
    assert_eq!((setup.code, check.code), (Some(0), Some(1)));
    for run in [setup, check] {
        let off = run
            .stdout
            .matches("server  installed: but switched off")
            .count();
        assert_eq!(off, 2, "{}", run.stdout);
    }
}

#[test]
fn only_codex_can_change_its_servers() {
    let machine = Machine::new();
    let refusal = r#"read -r line; echo '{"id":1,"result":{}}'
        read -r line; read -r line
        printf '%s\n' '{"id":2,"error":{"message":"the file\nis broken\n"}}'"#;
    let codex = machine.sandbox.script("bin/codex", refusal);
    let broken = machine.setup(&[]);
    fs::remove_file(&codex).unwrap();
    let missing = machine.setup(&[]);
    for (run, reason) in [
        (broken, "server  failed: Codex said: the file is broken"),
        (missing, "server  failed: there is no `codex`"),
    ] {
        assert_eq!(run.code, Some(1), "{}", run.stdout);
        assert_eq!(run.stdout.matches("failed").count(), 1, "{}", run.stdout);
        assert!(run.stdout.contains(reason), "{}", run.stdout);
    }
}

#[test]
fn what_the_previous_tool_did_for_the_same_jobs_goes() {
    let machine = Machine::new();
    let hook = |name: &str| {
        let command = format!("/cache/ork-fast {name}-hook --harness x --event y");
        json!({ "type": "command", "command": command })
    };
    let group = |hook: Value| json!({ "hooks": [hook] });
    let (gate, mail) = (group(hook("gate")), group(hook("mailbox")));
    let other = group(json!({ "type": "command", "command": "other" }));
    let hooks = json!({ "hooks": {
        "PreToolUse": [gate],
        "Stop": [mail, other],
        // ork has no hooks for these.
        "SubagentStart": [mail],
        "PreCompact": [other],
    } });
    machine.write(".claude/settings.json", &hooks.to_string());
    machine.write(".codex/hooks.json", &hooks.to_string());
    let by_name = json!({
        "agent-gate": { "PreToolUse": [gate] },
        "peer-mailbox": { "Stop": [hook("mailbox")] },
        "other": { "Stop": [other] },
    });
    machine.write(".gemini/config/hooks.json", &by_name.to_string());
    let servers = json!({ "mcpServers": { "peer-mailbox": { "url": "http://localhost/" } } });
    machine.write(".claude.json", &servers.to_string());
    machine.write(".gemini/config/mcp_config.json", &servers.to_string());
    machine.write(".codex/servers.json", r#"{ "peer-mailbox": {} }"#);
    let check = machine.setup(&["--check"]).stdout;
    assert_eq!(check.matches("not installed").count(), 6, "{check}");
    assert_eq!(machine.setup(&[]).code, Some(0));

    let files = [
        ".claude/settings.json",
        ".claude.json",
        ".codex/hooks.json",
        ".codex/servers.json",
        ".gemini/config/hooks.json",
        ".gemini/config/mcp_config.json",
    ];
    for file in files {
        let text = machine.read(file);
        assert!(text.contains("ork2"), "{file}: {text}");
        assert!(!text.contains("ork-fast"), "{file}: {text}");
        assert!(!text.contains("peer-mailbox"), "{file}: {text}");
    }
    let groups = |file: &str, event: &str| {
        let file = machine.json(file);
        let groups = file.pointer(&format!("/hooks/{event}"));
        groups
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    for file in [".claude/settings.json", ".codex/hooks.json"] {
        assert_eq!(
            groups(file, "PreCompact"),
            std::slice::from_ref(&other),
            "{file}"
        );
        assert!(groups(file, "SubagentStart").is_empty(), "{file}");
    }
    assert_eq!(
        groups(".claude/settings.json", "Stop").first(),
        Some(&other)
    );
    // Codex trusts a hook by its place, so this one still is the second.
    assert_eq!(groups(".codex/hooks.json", "Stop").get(1), Some(&other));
    let antigravity = machine.json(".gemini/config/hooks.json");
    let names: Vec<_> = antigravity.as_object().unwrap().keys().collect();
    assert_eq!(names, ["ork", "other"]);
}

//! The MCP server among those that a harness has already, and what becomes of the previous mailbox.

use std::fs;

use serde_json::{Value, json};

use super::Machine;
use crate::harness::prompt;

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
    let mut codex = json!({ "ork": server("codex") });
    codex["ork"]["env_vars"] = json!(["ORK_HOME", "ORK_RUN"]);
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
    let servers = json!({ "ork": { "command": "/old/ork", "args": ["mcp", "old"], "timeout": 9 } });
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
    let server =
        |harness: &str| json!({ "command": machine.ork, "timeout": 9, "args": ["mcp", harness] });
    let claude = &machine.json(".claude.json")["mcpServers"]["ork"];
    assert_eq!(claude, &server("claude-code"));
    let mut codex = server("codex");
    codex["env_vars"] = json!(["ORK_HOME", "ORK_RUN"]);
    assert_eq!(machine.json(".codex/servers.json")["ork"], codex);
}

#[test]
fn an_entry_for_codex_names_the_variables_that_the_server_reads() {
    let machine = Machine::new();
    assert_eq!(machine.setup(&[]).code, Some(0));
    let mut servers = machine.json(".codex/servers.json");
    let mixed = json!(["ORK_RUN", "TOKEN", "ORK_HOME"]);
    for (names, code, after) in [
        (json!(null), 1, json!(["ORK_HOME", "ORK_RUN"])),
        (json!(["ORK_RUN"]), 1, json!(["ORK_RUN", "ORK_HOME"])),
        (json!(["TOKEN"]), 1, json!(["TOKEN", "ORK_HOME", "ORK_RUN"])),
        // The user may have added others.
        (mixed.clone(), 0, mixed),
    ] {
        servers["ork"]["env_vars"] = names;
        machine.write(".codex/servers.json", &servers.to_string());
        let check = machine.setup(&["--check"]);
        assert_eq!(check.code, Some(code), "{after}: {}", check.stdout);
        let outdated = check.stdout.matches("server  out of date").count();
        assert_eq!(outdated, usize::from(code == 1), "{after}");
        assert_eq!(machine.setup(&[]).code, Some(0));
        servers["ork"]["env_vars"] = after;
        assert_eq!(machine.json(".codex/servers.json"), servers);
    }
}

#[test]
fn the_server_in_codex_knows_its_home_and_whether_it_is_for_a_worker() {
    let machine = Machine::new();
    assert_eq!(machine.setup(&[]).code, Some(0));
    let servers = machine.json(".codex/servers.json");
    // A server gets a variable that is set for Codex only if its entry names it.
    let ask = |variable: &str, value: &str, request: &Value| {
        let names = servers["ork"]["env_vars"].as_array();
        let mut server = machine.sandbox.prepare(&["mcp", "codex"]);
        if names.is_some_and(|names| names.contains(&json!(variable))) {
            server = server.env(variable, value);
        }
        server.input(&format!("{request}\n")).run().stdout
    };
    let list = json!({ "id": 1, "method": "tools/list" });
    let (session, worker) = (ask("OTHER", "1", &list), ask("ORK_RUN", "1", &list));
    assert!(session.contains("mail_send"), "{session}");
    assert!(worker.contains(r#""tools":[]"#), "{worker}");

    let home = machine.path("state").display().to_string();
    let hook = machine.sandbox.prepare(&["hook", "codex"]);
    let event = prompt("codex", "own", "/").to_string();
    let hook = hook.env("ORK_HOME", &home).input(&event).run();
    assert_eq!(hook.code, Some(0), "{}", hook.stderr);
    let call = json!({ "name": "status", "arguments": {} });
    let status = json!({ "id": 1, "method": "tools/call", "params": call });
    let status = ask("ORK_HOME", &home, &status);
    assert!(status.contains("  working "), "{status}");
}

#[test]
fn the_usual_home_has_its_servers_inside_when_the_variable_names_it() {
    let machine = Machine::new();
    assert_eq!(machine.setup(&[]).code, Some(0));
    let beside = machine.read(".claude.json");
    let before = r#"{ "startups": 12, "mcpServers": { "peer-mailbox": { "url": "http://127.0.0.1:8765/mcp" } } }"#;
    let server = json!({ "command": machine.ork, "args": ["mcp", "claude-code"] });
    let after = json!({ "startups": 12, "mcpServers": { "ork": server } });
    for end in ["", "/"] {
        machine.write(".claude/.claude.json", before);
        let home = machine.path(".claude").display().to_string() + end;
        let setup = |arguments: &[&str]| {
            let setup = machine.prepare(arguments);
            setup.env("CLAUDE_CONFIG_DIR", &home).run().code
        };
        assert_eq!(setup(&["--check"]), Some(1), "{home}");
        assert_eq!(setup(&[]), Some(0), "{home}");
        assert_eq!(setup(&["--check"]), Some(0), "{home}");
        assert_eq!(machine.json(".claude/.claude.json"), after, "{home}");
        assert_eq!(machine.read(".claude.json"), beside, "{home}");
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
        "Notification": [mail],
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
    let servers =
        json!({ "mcpServers": { "peer-mailbox": { "url": "http://127.0.0.1:8765/mcp" } } });
    machine.write(".claude.json", &servers.to_string());
    machine.write(".gemini/config/mcp_config.json", &servers.to_string());
    machine.write(
        ".codex/servers.json",
        r#"{ "peer-mailbox": { "command": "python3", "args": ["/opt/mailbox_mcp.py"] } }"#,
    );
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
        assert!(groups(file, "Notification").is_empty(), "{file}");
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

#[test]
fn a_freshly_built_binary_can_check_whether_an_installed_copy_has_setup_work() {
    let mut machine = Machine::new();
    let installed = machine.sandbox.path("bin/ork");
    fs::copy(env!("CARGO_BIN_EXE_ork"), &installed).unwrap();
    machine.ork.clone_from(&installed);
    machine.codex(true, &["trusted"; 10]);

    // Before `bin/ork setup`, the uninstalled binary's `setup --check` sees work to do (exit 1).
    let before = machine.sandbox.ork(&["setup", "--check"]);
    assert_eq!(before.code, Some(1), "{}", before.stdout);

    // Run `bin/ork setup` via the separate installed binary on PATH.
    let install = machine.setup(&[]);
    assert_eq!(
        install.code,
        Some(0),
        "{}{}",
        install.stdout,
        install.stderr
    );

    // Now the freshly built binary (a different file from `bin/ork`) finds nothing left to do.
    let after = machine.sandbox.ork(&["setup", "--check"]);
    assert_eq!(after.code, Some(0), "{}{}", after.stdout, after.stderr);

    // When a configured hook becomes outdated, `setup --check` exits 1 again.
    let outdated = machine.read(".claude/settings.json").replace("10", "5");
    machine.write(".claude/settings.json", &outdated);
    assert_eq!(machine.sandbox.ork(&["setup", "--check"]).code, Some(1));
}

#[test]
fn every_previous_peer_mailbox_form_is_replaced() {
    let machine = Machine::new();
    let auth = json!({ "Authorization": "Bearer token" });
    let claude_http = json!({
        "mcpServers": {
            "peer-mailbox": { "type": "http", "url": "http://127.0.0.1:8765/mcp", "headers": auth }
        }
    });
    let gemini_http = json!({
        "mcpServers": {
            "peer-mailbox": { "serverUrl": "http://127.0.0.1:8765/mcp", "headers": auth }
        }
    });
    let codex_http = json!({
        "peer-mailbox": { "url": "http://127.0.0.1:8765/mcp", "http_headers": auth }
    });
    machine.write(".claude.json", &claude_http.to_string());
    machine.write(".gemini/config/mcp_config.json", &gemini_http.to_string());
    machine.write(".codex/servers.json", &codex_http.to_string());
    assert_eq!(machine.setup(&[]).code, Some(0));

    let files = [
        ".claude.json",
        ".codex/servers.json",
        ".gemini/config/mcp_config.json",
    ];
    for file in files {
        let text = machine.read(file);
        assert!(
            !text.contains("peer-mailbox") && text.contains("ork2"),
            "{file}: {text}"
        );
    }

    let script = json!({ "command": "python3", "args": ["/opt/ork/mailbox_mcp.py"] });
    let wrapped = json!({ "mcpServers": { "peer-mailbox": script } }).to_string();
    machine.write(".claude.json", &wrapped);
    machine.write(".gemini/config/mcp_config.json", &wrapped);
    machine.write(
        ".codex/servers.json",
        &json!({ "peer-mailbox": script }).to_string(),
    );
    assert_eq!(machine.setup(&[]).code, Some(0));
    for file in files {
        let text = machine.read(file);
        assert!(
            !text.contains("peer-mailbox") && text.contains("ork2"),
            "{file}: {text}"
        );
    }
}

#[test]
fn unrelated_ork_and_peer_mailbox_servers_stay_untouched_and_are_reported() {
    let machine = Machine::new();
    let foreign_ork = json!({ "command": "/opt/other/ork", "args": ["serve"] });
    let no_mcp_arg = json!({ "command": "/old/ork", "timeout": 9 });
    // Near-misses of the previous tool's forms still belong to others.
    let foreign_mail = json!({ "url": "http://127.0.0.1:8765/other" });
    let foreign_script = json!({ "command": "python3", "args": ["/opt/not_mailbox_mcp.py"] });

    let claude_before = json!({ "mcpServers": { "ork": foreign_ork } }).to_string();
    let gemini_before = json!({ "mcpServers": { "peer-mailbox": foreign_mail } }).to_string();
    let codex_before = json!({ "ork": no_mcp_arg, "peer-mailbox": foreign_script }).to_string();
    machine.write(".claude.json", &claude_before);
    machine.write(".gemini/config/mcp_config.json", &gemini_before);
    machine.write(".codex/servers.json", &codex_before);

    let check = machine.setup(&["--check"]);
    assert_eq!(check.code, Some(1), "{}", check.stdout);
    let mentioned: Vec<_> = [
        "name `ork`",
        "name `peer-mailbox`",
        "names `ork` and `peer-mailbox`",
    ]
    .into_iter()
    .filter(|text| check.stdout.contains(text))
    .collect();
    assert_eq!(mentioned.len(), 3, "{}", check.stdout);

    // Install fails to overwrite foreign `ork`, installs beside foreign `peer-mailbox`, and keeps all three.
    let install = machine.setup(&[]);
    assert_eq!(install.code, Some(1), "{}", install.stdout);
    assert_eq!(machine.read(".claude.json"), claude_before);
    assert_eq!(machine.json(".codex/servers.json")["ork"], no_mcp_arg);
    assert_eq!(
        machine.json(".codex/servers.json")["peer-mailbox"],
        foreign_script
    );
    let gemini = machine.json(".gemini/config/mcp_config.json");
    assert_eq!(gemini["mcpServers"]["peer-mailbox"], foreign_mail);
    assert_eq!(
        gemini["mcpServers"]["ork"]["args"],
        json!(["mcp", "antigravity"])
    );

    // Remove takes out only ork's own server in Antigravity, leaves others' servers untouched,
    // neither names them nor ends with an error.
    let remove = machine.setup(&["--remove"]);
    assert_eq!(remove.code, Some(0), "{}{}", remove.stdout, remove.stderr);
    for words in ["left alone", "peer-mailbox", "name `ork`"] {
        assert!(!remove.stdout.contains(words), "{}", remove.stdout);
    }
    assert_eq!(machine.read(".claude.json"), claude_before);
    assert_eq!(machine.json(".codex/servers.json")["ork"], no_mcp_arg);
    let gemini_after = machine.json(".gemini/config/mcp_config.json");
    assert_eq!(
        gemini_after["mcpServers"],
        json!({ "peer-mailbox": foreign_mail })
    );
}

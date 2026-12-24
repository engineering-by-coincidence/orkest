//! Lookalike tests for every content-matched row, plus clean homes without the previous tool.

use std::cell::RefCell;
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::time::Duration;

use super::tests_copies::TempArea;
use crate::install::{Machine, RunMode, run};
use crate::process::CmdError;

fn write(base: &Path, rel: &str, content: &str) {
    let path = base.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

#[test]
fn lookalikes_for_every_row_stay_completely_untouched() {
    let area = TempArea::new("lookalikes");
    let home = area.root.join("home");
    let target_dir = area.root.join("target");
    let built_ork = target_dir.join("release/ork");
    fs::create_dir_all(built_ork.parent().unwrap()).unwrap();
    fs::write(&built_ork, b"\x7fELF-current-ork").unwrap();

    seed_moved_lookalikes(&home, &built_ork);
    seed_changed_lookalikes(&home);

    let calls = RefCell::new(Vec::<String>::new());
    let exec = |_: RunMode, prog: &str, args: &[&str]| -> Result<String, CmdError> {
        calls
            .borrow_mut()
            .push(format!("{prog} {}", args.join(" ")));
        if args == ["--version"] {
            return Ok("ork 0.1.0\n".to_owned());
        }
        if prog == "ps" {
            return Ok("/usr/sbin/syslogd\n".to_owned());
        }
        Ok(String::new())
    };
    let machine = Machine {
        home: home.clone(),
        claude_home: None,
        codex_home: None,
        path: OsString::from(home.join(".local/bin")),
        cargo: "cargo".to_owned(),
        target_dir,
        built_ork,
        is_mac: true,
        copies: home.join(".local/state/ork-install/2026-12-24T01-00-00Z"),
        is_check: false,
        desktop: false,
        stop_timeout: Duration::from_millis(20),
        stop_poll: Duration::from_millis(2),
        exec: &exec,
    };

    let rep = run(&machine);
    assert!(rep.ok, "{:?}", rep.problems);
    assert_eq!(
        rep.lines,
        [
            "install  ~/.local/bin/ork", "setup    ~/.local/bin/ork",
            "install  ~/.config/herdr-app"
        ]
    );
    assert!(!machine.copies.exists());
    assert!(!calls.borrow().iter().any(|c| c.starts_with("kill ")));
    verify_lookalikes_preserved(&home);
}

fn seed_moved_lookalikes(home: &Path, built_ork: &Path) {
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    fs::create_dir_all(home.join(".agents/skills")).unwrap();

    for (idx, name) in ["orchestrate", "agent-executor", "monitor", "ai-usage"]
        .into_iter()
        .enumerate()
    {
        symlink(
            format!("/opt/custom-skills/skill-{idx}"),
            home.join(".agents/skills").join(name),
        )
        .unwrap();
    }
    for name in ["swarm", "cleanup", "side", "update", "chief"] {
        write(
            home,
            &format!(".agents/skills/{name}/SKILL.md"),
            "# Personal skill\nNothing from the other tool here.\n",
        );
    }
    write(home, ".agents/skills/custom.mailbox-bak.1234", "keep");
    write(home, ".agents/skills/swarm.mailbox-bak.latest", "keep");

    fs::create_dir_all(home.join(".claude/skills")).unwrap();
    symlink(
        home.join(".agents/skills/cleanup"),
        home.join(".claude/skills/cleanup"),
    )
    .unwrap();
    symlink(
        "/opt/custom-skills/monitor",
        home.join(".claude/skills/monitor"),
    )
    .unwrap();

    for cmd in [
        "account", "chief", "cleanup", "horde", "side", "swarm", "update",
    ] {
        write(
            home,
            &format!(".claude/commands/{cmd}.md"),
            "Run my own project workflow.\n",
        );
    }
    write(home, ".claude/commands/other.md.mailbox-bak.99", "keep");

    fs::copy(built_ork, home.join(".local/bin/ork")).unwrap();
    fs::set_permissions(
        home.join(".local/bin/ork"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    write(
        home,
        ".local/bin/monitor",
        "#!/bin/sh\nexec /usr/local/Cellar/sysmon/bin/sysmon \"$@\"\n",
    );
    write(home, ".config/orkest/shell.zsh", "# Handwritten notes\n");
    write(home, ".config/orchestrate/orkest.sh", "# Handwritten\n");
    write(home, ".zshrc", "export PATH=\"$HOME/.local/bin:$PATH\"\n");
    write(
        home,
        "Applications/Monitor.app/Contents/Info.plist",
        "<plist><string>com.example.system-monitor</string></plist>",
    );
    write(
        home,
        "Applications/AI Usage.app/Contents/Info.plist",
        "<plist><string>com.example.ai-tracker</string></plist>",
    );
}

fn seed_changed_lookalikes(home: &Path) {
    write(
        home,
        ".claude.json",
        r#"{"mcpServers": {"monitor": {"command": "/usr/bin/monitor-custom"}, "ai-usage": {"command": "npx"}}}"#,
    );
    write(
        home,
        ".claude/settings.json",
        r#"{"statusLine": {"command": "starship"}, "permissions": {"allow": ["Bash(git status)"]}}"#,
    );
    write(
        home,
        ".gemini/config/mcp_config.json",
        r#"{"mcpServers": {"custom-mail": {"url": "https://mail.example.com"}}}"#,
    );
    write(
        home,
        ".kiro/settings/mcp.json",
        r#"{"mcpServers": {"peer-mailbox": {"url": "https://mail.example.com"}}}"#,
    );
    write(
        home,
        ".config/opencode/opencode.jsonc",
        "// user comment\n{\"mcp\": {\"peer-mailbox\": {\"url\": \"https://remote\"}}, \"permission\": {\"bash\": {\"git *\": \"allow\"}}}\n",
    );
    write(
        home,
        ".codex/config.toml",
        "[mcp_servers.monitor]\ncommand = \"/usr/bin/custom-mon\"\n[tui]\nstatus_line_provider = \"mine\"\n[features]\ntui_extensions_statusline = true\n",
    );
    write(
        home,
        ".config/herdr/config.toml",
        "tab_bar_right = [{ command = \"ork herdr-status\" }, { command = \"battery\" }]\n[[keys.command]]\ncommand = \"pane.close\"\n",
    );
    write(
        home,
        ".config/herdr-app/layouts/custom.json",
        r#"{"id": "orkest", "theme": "winamp-silver", "content": {"mod": "terminal"}}"#,
    );
    write(
        home,
        ".config/herdr-app/programs.json",
        r#"{"programs": {"ork-claude": {"run": "claude --model opus"}, "ork-codex": {"run": "ork2 codex"}}}"#,
    );
    write(
        home,
        ".config/herdr-app/mods/orkest/index.js",
        "export function render() { return 'mine'; }\n",
    );
    write(
        home,
        ".config/herdr-app/themes/winamp-silver.json",
        "{\"bg\": \"#c0c0c0\"}\n",
    );
    write(
        home,
        ".cache/orchestrate/mailbox-daemon-v1/state.json",
        r#"{"pid": 777}"#,
    );
}

fn verify_lookalikes_preserved(home: &Path) {
    assert!(
        home.join("Applications/Monitor.app/Contents/Info.plist")
            .exists()
    );
    assert!(home.join(".config/herdr-app/mods/orkest/index.js").exists());
    let custom_layout =
        fs::read_to_string(home.join(".config/herdr-app/layouts/custom.json")).unwrap();
    assert!(custom_layout.contains("winamp-silver"));
    let codex_cfg = fs::read_to_string(home.join(".codex/config.toml")).unwrap();
    assert!(codex_cfg.contains("tui_extensions_statusline = true"));
}

#[test]
fn clean_home_without_previous_tool_and_failed_herdr_unlink_reminder() {
    let area = TempArea::new("clean-home");
    let home = area.root.join("home");
    fs::create_dir_all(home.join(".claude")).unwrap();

    let target_dir = area.root.join("target");
    let built_ork = target_dir.join("release/ork");
    fs::create_dir_all(built_ork.parent().unwrap()).unwrap();
    fs::write(&built_ork, b"\x7fELF-fresh-ork").unwrap();

    let exec = |_: RunMode, prog: &str, _: &[&str]| -> Result<String, CmdError> {
        if prog == "herdr" {
            return Err("herdr not running".into());
        }
        Ok(String::new())
    };
    let machine = Machine {
        home: home.clone(),
        claude_home: None,
        codex_home: None,
        path: OsString::from(home.join(".local/bin")),
        cargo: "cargo".to_owned(),
        target_dir,
        built_ork,
        is_mac: false,
        copies: home.join(".local/state/ork-install/2026-12-24T02-00-00Z"),
        is_check: false,
        desktop: false,
        stop_timeout: Duration::from_millis(20),
        stop_poll: Duration::from_millis(2),
        exec: &exec,
    };

    let rep = run(&machine);
    assert!(rep.ok);
    assert_eq!(
        rep.lines,
        ["install  ~/.local/bin/ork", "setup    ~/.local/bin/ork"]
    );
    assert!(!machine.copies.exists());
    assert_eq!(rep.copies_tilde, None);
    assert_eq!(
        rep.left_for_you,
        [
            "Give agents the permissions that README.md lists under \"Install\", if you want them to use ork without asking."
        ]
    );

    write(
        &home,
        ".config/herdr/plugins.json",
        r#"{"plugins": ["orkest.swarms"]}"#,
    );
    let exec_with_ork = |_: RunMode, prog: &str, args: &[&str]| -> Result<String, CmdError> {
        if args == ["--version"] {
            return Ok("ork 0.1.0\n".to_owned());
        }
        if prog == "herdr" {
            return Err("unlink failed".into());
        }
        Ok(String::new())
    };
    let machine2 = Machine {
        desktop: true,
        exec: &exec_with_ork,
        ..machine
    };
    let rep2 = run(&machine2);
    assert!(rep2.ok);
    assert!(
        rep2.lines
            .contains(&"install  ~/.local/share/plasma/plasmoids/ork.quota".to_owned())
    );
    assert!(
        rep2.left_for_you
            .contains(&"Run herdr plugin unlink orkest.swarms.".to_owned())
    );
}

#[test]
fn covers_script_ork_dangling_skill_link_existing_quota_app_and_policy_suppression() {
    assert_eq!(
        crate::install::parse_options(&["--desktop", "--check"]),
        Some(crate::install::Options {
            is_check: true,
            desktop: true,
        })
    );
    assert_eq!(crate::install::parse_options(&["--bogus"]), None);

    let area = TempArea::new("extra-rules");
    let home = area.root.join("home");
    let target_dir = area.root.join("target");
    let built_ork = target_dir.join("release/ork");
    fs::create_dir_all(built_ork.parent().unwrap()).unwrap();
    fs::write(&built_ork, b"\x7fELF-ork").unwrap();
    seed_extra_rules_home(&home);

    let exec = |_: RunMode, _: &str, _: &[&str]| -> Result<String, CmdError> { Ok(String::new()) };
    let machine = Machine {
        home: home.clone(),
        claude_home: None,
        codex_home: None,
        path: OsString::from(home.join(".local/bin")),
        cargo: "cargo".to_owned(),
        target_dir,
        built_ork,
        is_mac: true,
        copies: home.join(".local/state/ork-install/2026-12-24T03-00-00Z"),
        is_check: false,
        desktop: false,
        stop_timeout: Duration::from_millis(20),
        stop_poll: Duration::from_millis(2),
        exec: &exec,
    };

    let rep = run(&machine);
    assert!(rep.ok, "{:?}", rep.problems);
    assert!(
        rep.rollback_removes.is_empty(),
        "{:?}",
        rep.rollback_removes
    );
    for expected in [
        "move     ~/.local/bin/ork",
        "move     ~/.claude/skills/side",
        "install  ~/Applications/Ork Quota.app",
    ] {
        assert!(rep.lines.contains(&expected.to_owned()), "{expected}");
    }
    assert!(!rep.left_for_you.iter().any(|n| n.contains("policy.json")));
    assert_eq!(
        fs::read_to_string(home.join(".gemini/antigravity/settings.json")).unwrap(),
        r#"{"permissions": {"allow": []}}"#
    );
    assert_eq!(
        fs::read_to_string(home.join(".config/opencode/opencode.json")).unwrap(),
        r#"{"mcp": {}}"#
    );
    assert_eq!(
        fs::read_to_string(home.join(".claude/.claude.json")).unwrap(),
        r#"{"mcpServers": {}}"#
    );
}

fn seed_extra_rules_home(home: &Path) {
    write(
        home,
        ".local/bin/ork",
        "#!/bin/sh\nexec node /opt/cli/ork.mjs \"$@\"\n",
    );
    fs::create_dir_all(home.join(".claude/skills")).unwrap();
    symlink(
        home.join(".agents/skills/side"),
        home.join(".claude/skills/side"),
    )
    .unwrap();
    write(
        home,
        ".config/agent-executor/command-approval.json",
        r#"{"files": {"/p": {"entries": ["Bash(ork:*)"], "ask_entries": []}}}"#,
    );
    write(
        home,
        ".gemini/antigravity/settings.json",
        r#"{"permissions": {"allow": ["Bash(ork:*)"]}}"#,
    );
    write(
        home,
        ".config/opencode/opencode.json",
        r#"{"mcp": {"monitor": {"command": "/a/bin/monitor"}}}"#,
    );
    write(
        home,
        ".claude/.claude.json",
        r#"{"mcpServers": {"ai-usage": {"command": "/a/bin/ai-usage"}}}"#,
    );
    write(
        home,
        ".config/orchestrate/config.json",
        r#"{"repoPolicies": {}}"#,
    );
    write(home, ".config/ork/policy.json", "{}\n");
    write(
        home,
        "Applications/Ork Quota.app/Contents/Info.plist",
        "<plist/>",
    );
}

#[test]
fn foreign_localhost_peer_mailbox_stays_and_each_previous_form_goes() {
    let area = TempArea::new("peer-mailbox-exact");
    let home = area.root.join("home");
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    let noop = |_: RunMode, _: &str, args: &[&str]| -> Result<String, CmdError> {
        if args == ["--version"] {
            return Ok("ork 0.1.0\n".to_owned());
        }
        Ok(String::new())
    };

    let ag_foreign =
        r#"{"mcpServers": {"peer-mailbox": {"serverUrl": "http://127.0.0.1:8765/sse"}}}"#;
    let kiro_foreign = r#"{"mcpServers": {"peer-mailbox": {"url": "http://127.0.0.1:8765/api", "args": ["--host", "127.0.0.1", "/opt/my_mailbox_mcp.py"]}}}"#;
    let opencode_tls = r#"{"mcp": {"peer-mailbox": {"url": "https://127.0.0.1:8765/mcp"}}}"#;
    let opencode_cmd = r#"{"mcp": {"peer-mailbox": {"command": ["node", "/opt/my_mailbox_mcp.py", "127.0.0.1"]}}}"#;
    write(&home, ".gemini/config/mcp_config.json", ag_foreign);
    write(&home, ".kiro/settings/mcp.json", kiro_foreign);
    write(&home, ".config/opencode/opencode.jsonc", opencode_tls);
    write(&home, ".config/opencode/opencode.json", opencode_cmd);

    let rep = run(&super::tests_copies::base_machine(&area, &home, &noop));
    assert!(rep.ok, "{:?}", rep.problems);
    for (rel, expected) in [
        (".gemini/config/mcp_config.json", ag_foreign),
        (".kiro/settings/mcp.json", kiro_foreign),
        (".config/opencode/opencode.jsonc", opencode_tls),
        (".config/opencode/opencode.json", opencode_cmd),
    ] {
        assert_eq!(
            fs::read_to_string(home.join(rel)).unwrap(),
            expected,
            "{rel}"
        );
    }

    write(
        &home,
        ".gemini/config/mcp_config.json",
        r#"{"mcpServers": {"peer-mailbox": {"serverUrl": "http://127.0.0.1:8765/mcp"}}}"#,
    );
    write(
        &home,
        ".gemini/settings.json",
        r#"{"mcpServers": {"peer-mailbox": {"httpUrl": "http://127.0.0.1:9100/mcp"}}}"#,
    );
    write(
        &home,
        ".kiro/settings/mcp.json",
        r#"{"mcpServers": {"peer-mailbox": {"command": "python3", "args": ["-u", "/opt/prev/mailbox_mcp.py"]}}}"#,
    );
    write(
        &home,
        ".config/opencode/opencode.jsonc",
        r#"{"mcp": {"peer-mailbox": {"url": "http://127.0.0.1:8765/mcp"}}}"#,
    );
    write(
        &home,
        ".config/opencode/opencode.json",
        r#"{"mcp": {"peer-mailbox": {"command": ["python3", "/opt/prev/mailbox_mcp.py"]}}}"#,
    );

    let mut m2 = super::tests_copies::base_machine(&area, &home, &noop);
    m2.copies = home.join(".local/state/ork-install/2026-12-24T04-00-00Z");
    let rep2 = run(&m2);
    assert!(rep2.ok, "{:?}", rep2.problems);
    for (rel, empty) in [
        (".gemini/config/mcp_config.json", r#"{"mcpServers": {}}"#),
        (".gemini/settings.json", r#"{"mcpServers": {}}"#),
        (".kiro/settings/mcp.json", r#"{"mcpServers": {}}"#),
        (".config/opencode/opencode.jsonc", r#"{"mcp": {}}"#),
        (".config/opencode/opencode.json", r#"{"mcp": {}}"#),
    ] {
        assert_eq!(fs::read_to_string(home.join(rel)).unwrap(), empty, "{rel}");
    }
}

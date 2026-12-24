//! End-to-end whole-home tests on macOS and Linux: `--check`, realistic `ork setup` & adapters,
//! full report and whole-tree comparison, call order, second run, and printed rollback commands.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use super::tests_copies::TempArea;
use super::tests_fixture::{EntryState, populate_full_home, snapshot_tree, snapshot_with_times};
use super::tests_mock_host::MockHost;
use crate::install::{Machine, Report, RunMode, run};

#[test]
fn full_macos_home_check_install_order_second_run_and_printed_rollback() {
    exercise_platform(true);
}

#[test]
fn full_linux_home_check_install_order_second_run_and_printed_rollback() {
    exercise_platform(false);
}

fn exercise_platform(is_mac: bool) {
    let area = TempArea::new(if is_mac { "full-mac" } else { "full-linux" });
    let home = area.root.join("home");
    populate_full_home(&home, is_mac);

    let target_dir = area.root.join("target");
    let built_ork = target_dir.join("release/ork");
    fs::create_dir_all(built_ork.parent().unwrap()).unwrap();
    fs::write(&built_ork, b"\x7fELF-new-ork-binary").unwrap();

    let before_times = snapshot_with_times(&home);
    let before_tree = snapshot_tree(&home);

    let check_host = MockHost::new();
    let check_exec = |m, p: &str, a: &[&str]| check_host.handle(&home, is_mac, m, p, a);
    let check_machine = Machine {
        home: home.clone(),
        claude_home: None,
        codex_home: None,
        path: OsString::from(home.join(".local/bin")),
        cargo: "cargo".to_owned(),
        target_dir,
        built_ork,
        is_mac,
        copies: home.join(".local/state/ork-install/2026-12-24T10-00-00Z"),
        is_check: true,
        desktop: false,
        stop_timeout: Duration::from_millis(50),
        stop_poll: Duration::from_millis(2),
        exec: &check_exec,
    };
    let check_rep = run(&check_machine);
    assert!(check_rep.ok, "{:?}", check_rep.problems);
    assert!(
        !check_host
            .calls
            .borrow()
            .iter()
            .any(|c| c.contains("setup --check"))
    );
    assert_eq!(snapshot_with_times(&home), before_times);
    assert!(!check_machine.copies.exists());

    let real_host = MockHost::new();
    let real_exec = |m, p: &str, a: &[&str]| real_host.handle(&home, is_mac, m, p, a);
    let copies_dir = home.join(".local/state/ork-install/2026-12-24T10-00-01Z");
    let real_machine = Machine {
        copies: copies_dir,
        is_check: false,
        exec: &real_exec,
        ..check_machine
    };
    let real_rep = run(&real_machine);
    assert!(real_rep.ok, "{:?}", real_rep.problems);
    assert_eq!(real_rep.lines, expected_full_lines(is_mac));
    assert_eq!(check_rep.lines, real_rep.lines);
    assert_eq!(check_rep.left_for_you, real_rep.left_for_you);

    verify_call_order(
        &real_host.calls.borrow(),
        &home,
        &real_machine.copies,
        &real_machine.target_dir,
        &real_machine.built_ork,
        is_mac,
    );
    verify_every_path_accounted_for(&before_tree, &snapshot_tree(&home), &real_rep.lines);
    verify_left_for_you(&real_rep.left_for_you, is_mac);
    verify_second_run(&real_machine, &home, is_mac);
    verify_printed_rollback(&real_rep, &real_host, &home, &before_tree, is_mac);
}

fn expected_full_lines(is_mac: bool) -> Vec<String> {
    let mut lines = vec![
        "move     ~/.local/bin/ork".to_owned(),
        "stop     auto-update".to_owned(),
        "install  ~/.local/bin/ork".to_owned(),
    ];
    if is_mac {
        for label in [
            "local.monitor.observer", "local.monitor.bar", "local.ai-usage.bar",
        ] {
            lines.push(format!("stop     {label}"));
            lines.push(format!("move     ~/Library/LaunchAgents/{label}.plist"));
        }
    }
    for name in [
        "orchestrate", "agent-executor", "monitor", "ai-usage", "swarm", "cleanup", "side",
        "update", "chief", "swarm.mailbox-bak.17001",
    ] {
        lines.push(format!("move     ~/.agents/skills/{name}"));
    }
    for sh in [
        ".claude", ".claude-work", ".codex", ".codex-team", ".gemini/config",
        ".gemini/antigravity", ".gemini/antigravity-ide", ".config/opencode", ".kiro",
    ] {
        for skill in ["orchestrate", "monitor", "swarm"] {
            lines.push(format!("move     ~/{sh}/skills/{skill}"));
        }
        if sh == ".claude" {
            lines.push("move     ~/.claude/skills/chief.mailbox-bak.42".to_owned());
        }
    }
    for cmd in [
        "account.md", "chief.md", "cleanup.md", "horde.md", "side.md", "swarm.md", "update.md",
        "swarm.md.mailbox-bak.88",
    ] {
        lines.push(format!("move     ~/.claude/commands/{cmd}"));
    }
    lines.extend(expected_tail_lines(is_mac));
    lines
}

fn expected_tail_lines(is_mac: bool) -> Vec<String> {
    let mut lines = vec![
        "move     ~/.codex/rules/orkest.rules".to_owned(),
        "move     ~/.codex/rules/orkest-commands.rules".to_owned(),
        "move     ~/.codex-team/rules/orkest.rules".to_owned(),
        "move     ~/.codex-team/rules/orkest-commands.rules".to_owned(),
        "move     ~/.kiro/hooks/orkest-mailbox.json".to_owned(),
        "move     ~/.config/opencode/plugins/orkest-agent-statusline".to_owned(),
        "move     ~/.local/bin/ork.mailbox-bak.9001".to_owned(),
        "move     ~/.local/bin/monitor".to_owned(),
    ];
    if is_mac {
        lines.push("move     ~/Applications/Monitor.app".to_owned());
    } else {
        lines.push("move     ~/.local/share/plasma/plasmoids/com.loftshed.monitor".to_owned());
        lines.push("move     ~/.local/share/plasma/plasmoids/com.loftshed.aiusage".to_owned());
    }
    lines.extend([
        "change   ~/.claude.json: mcpServers.monitor, mcpServers.ai-usage".to_owned(),
        "change   ~/.claude/settings.json: statusLine, permissions.allow, permissions.ask"
            .to_owned(),
        "change   ~/.gemini/antigravity-cli/settings.json: statusLine, permissions.allow"
            .to_owned(),
        "change   ~/.gemini/config/mcp_config.json: mcpServers.monitor, mcpServers.peer-mailbox"
            .to_owned(),
        "change   ~/.gemini/settings.json: mcpServers.monitor, mcpServers.peer-mailbox".to_owned(),
        "change   ~/.kiro/settings/mcp.json: mcpServers.monitor, mcpServers.peer-mailbox"
            .to_owned(),
        "change   ~/.config/opencode/opencode.jsonc: mcp.ai-usage, mcp.peer-mailbox, permission.bash"
            .to_owned(),
        "change   ~/.codex/config.toml: mcp_servers.monitor, mcp_servers.orkest-statusline, tui.status_line_provider, features.tui_extensions_statusline"
            .to_owned(),
        "change   ~/.config/herdr/config.toml: keys.command, tab_bar_right".to_owned(),
        "unlink   orkest.swarms".to_owned(),
        "change   ~/.zshrc: managed block".to_owned(),
        "move     ~/.config/orkest/shell.zsh".to_owned(),
        "move     ~/.config/orchestrate/orkest.sh".to_owned(),
        "setup    ~/.local/bin/ork".to_owned(),
    ]);
    if is_mac {
        lines.push("stop     dev.loftshed.agent-mailbox".to_owned());
        lines.push("move     ~/Library/LaunchAgents/dev.loftshed.agent-mailbox.plist".to_owned());
    }
    lines.extend([
        "stop     mailbox_daemon.py".to_owned(),
        "install  ~/.config/herdr-app".to_owned(),
        "change   ~/.config/herdr-app/layouts/my-amp.json".to_owned(),
        "move     ~/.config/herdr-app/layouts/.state/my-amp.json".to_owned(),
        "change   ~/.config/herdr-app/keys.json".to_owned(),
        "change   ~/.config/herdr-app/programs.json: programs.ork-claude".to_owned(),
        "move     ~/.config/herdr-app/mods/orkest".to_owned(),
        "move     ~/.config/herdr-app/mods/amp-pane".to_owned(),
        "move     ~/.config/herdr-app/mods/.orkest-managed.json".to_owned(),
        "move     ~/.config/herdr-app/layouts/.orkest-managed.json".to_owned(),
        if is_mac {
            "install  ~/Applications/Ork Quota.app".to_owned()
        } else {
            "install  ~/.local/share/plasma/plasmoids/ork.quota".to_owned()
        },
    ]);
    lines
}

fn verify_every_path_accounted_for(
    before: &BTreeMap<String, EntryState>,
    after: &BTreeMap<String, EntryState>,
    report_lines: &[String],
) {
    let mut reported_paths = Vec::new();
    for line in report_lines {
        if let Some((_, rest)) = line.split_once(' ') {
            let path_part = rest.trim().split(':').next().unwrap_or("");
            let clean = path_part.strip_prefix("~/").unwrap_or(path_part);
            reported_paths.push(clean.to_owned());
        }
    }
    reported_paths.push("Applications".to_owned());
    let external_touched = [
        ".config/orchestrate/config.json",
        ".config/herdr/plugins.json",
        ".codex/hooks.json",
        ".gemini/config/hooks.json",
        "Library/LaunchAgents/ork.quota-bar.plist",
    ];
    let all_keys: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    for path in all_keys {
        if path == ".local/state" || path.starts_with(".local/state/ork-install") {
            continue;
        }
        if before.get(path) == after.get(path) {
            continue;
        }
        let covered_by_report = reported_paths
            .iter()
            .any(|rep| path == rep || path.starts_with(&format!("{rep}/")));
        let covered_by_external = external_touched.contains(&path.as_str());
        assert!(
            covered_by_report || covered_by_external,
            "unaccounted change at path `{path}`:\n  before: {:?}\n  after:  {:?}",
            before.get(path),
            after.get(path)
        );
    }
}

fn verify_second_run(real_machine: &Machine<'_>, home: &Path, is_mac: bool) {
    let after_first = snapshot_tree(home);
    let second_copies = home.join(".local/state/ork-install/2026-12-24T10-00-02Z");
    let second_machine = Machine {
        copies: second_copies.clone(),
        home: real_machine.home.clone(),
        claude_home: None,
        codex_home: None,
        path: real_machine.path.clone(),
        cargo: real_machine.cargo.clone(),
        target_dir: real_machine.target_dir.clone(),
        built_ork: real_machine.built_ork.clone(),
        ..*real_machine
    };
    let rep = run(&second_machine);
    assert!(rep.ok, "{:?}", rep.problems);
    assert_eq!(
        rep.lines,
        [
            "install  ~/.local/bin/ork",
            "setup    ~/.local/bin/ork",
            "install  ~/.config/herdr-app",
            if is_mac {
                "install  ~/Applications/Ork Quota.app"
            } else {
                "install  ~/.local/share/plasma/plasmoids/ork.quota"
            },
        ]
    );
    assert!(!second_copies.exists());
    assert_eq!(rep.copies_tilde, None);
    assert_eq!(snapshot_tree(home), after_first);
}

fn verify_printed_rollback(
    rep: &Report,
    host: &MockHost,
    home: &Path,
    before_tree: &BTreeMap<String, EntryState>,
    is_mac: bool,
) {
    let rendered = rep.render();
    let header_idx = rendered
        .iter()
        .position(|l| l == "To go back, run this here and then log in again:")
        .unwrap();
    let commands: Vec<&str> = rendered[header_idx + 1..]
        .iter()
        .take_while(|l| l.starts_with("  "))
        .map(|l| l.trim())
        .collect();
    let expected_quota_rm = if is_mac {
        "sh adapters/macos/install.sh --remove"
    } else {
        "sh adapters/plasma/install.sh --remove"
    };
    assert_eq!(
        commands,
        [
            "ork setup --remove",
            "cp -pPR ~/.local/state/ork-install/2026-12-24T10-00-01Z/home/. ~/",
            "sh adapters/herdr/install.sh --remove",
            expected_quota_rm,
        ]
    );
    assert_eq!(
        rendered
            .get(header_idx + 1 + commands.len())
            .map(String::as_str),
        Some(
            "It brings the files back as they were at 2026-12-24 10:00:01 UTC. What changed in them since is lost."
        )
    );

    for cmd in commands {
        if cmd == "ork setup --remove" {
            let ork = home.join(".local/bin/ork").to_string_lossy().into_owned();
            host.handle(
                home,
                is_mac,
                RunMode::Attached,
                &ork,
                &["setup", "--remove"],
            )
            .unwrap();
        } else if let Some(rest) = cmd.strip_prefix("cp -pPR ") {
            let (src, dst) = rest.split_once(' ').unwrap();
            let src_abs = src.replacen("~/", &format!("{}/", home.display()), 1);
            let dst_abs = dst.replacen("~/", &format!("{}/", home.display()), 1);
            let status = Command::new("cp")
                .args(["-pPR", &src_abs, &dst_abs])
                .status()
                .unwrap();
            assert!(status.success(), "cp -pPR failed");
        } else if let Some(script_args) = cmd.strip_prefix("sh ") {
            let parts: Vec<&str> = script_args.split_whitespace().collect();
            host.handle(home, is_mac, RunMode::Quiet, "sh", &parts)
                .unwrap();
        } else {
            panic!("unexpected rollback command: {cmd}");
        }
    }

    fs::remove_dir_all(home.join(".local/state/ork-install")).unwrap();
    let _ = fs::remove_dir(home.join(".local/state"));
    assert_eq!(&snapshot_tree(home), before_tree);
}

fn verify_call_order(
    calls: &[String],
    home: &Path,
    copies_dir: &Path,
    target_dir: &Path,
    built_ork: &Path,
    is_mac: bool,
) {
    let ork = home.join(".local/bin/ork").display().to_string();
    let moved_ork = copies_dir.join("home/.local/bin/ork").display().to_string();
    let target = target_dir.display();
    let built = built_ork.display();
    let mut expected = vec![
        format!("cargo build --release --locked --package ork --target-dir {target}"),
        format!("{built} setup --check"),
        format!("{moved_ork} update disable --quiet"),
    ];
    if is_mac {
        expected.push("id -u".to_owned());
        for label in [
            "local.monitor.observer", "local.monitor.bar", "local.ai-usage.bar",
        ] {
            expected.push(format!("launchctl bootout gui/501/{label}"));
            expected.push(format!("launchctl print gui/501/{label}"));
        }
    }
    expected.push("herdr plugin unlink orkest.swarms".to_owned());
    expected.push(format!("{ork} setup"));
    if is_mac {
        expected.push("launchctl bootout gui/501/dev.loftshed.agent-mailbox".to_owned());
        expected.push("launchctl print gui/501/dev.loftshed.agent-mailbox".to_owned());
    }
    expected.extend([
        "ps -o command= -p 31337".to_owned(),
        "kill 31337".to_owned(),
        "ps -o command= -p 31337".to_owned(),
        format!("sh adapters/herdr/install.sh --ork {ork}"),
        if is_mac {
            format!("sh adapters/macos/install.sh --ork {ork}")
        } else {
            format!("sh adapters/plasma/install.sh --ork {ork}")
        },
    ]);
    // The question about a service is repeated until launchd has ended it.
    let mut calls = calls.to_vec();
    calls.dedup();
    assert_eq!(calls, expected);
}

fn verify_left_for_you(notes: &[String], is_mac: bool) {
    for needle in [
        "Restart the sessions",
        "Open new terminals: a shell that is open still has the previous start functions, which fail now.",
        "trust the hooks under /hooks",
        "README.md lists under \"Install\"",
        "~/.config/ork/policy.json",
    ] {
        assert!(
            notes.iter().any(|n| n.contains(needle)),
            "missing note: {needle}"
        );
    }
    assert_eq!(
        notes.iter().any(|n| n.contains("widget Ork Quota")),
        !is_mac
    );

    let files_note = notes
        .iter()
        .find(|n| n.starts_with("These files still name commands"))
        .unwrap();
    assert!(files_note.contains("~/.claude/CLAUDE.md (run_agent.py, ork chief)"));
    assert!(!files_note.contains(".claude-work/CLAUDE.md"));
    assert!(!files_note.contains("ork progress"));
    if !is_mac {
        assert!(files_note.contains("~/.config/systemd/user/mailbox.service (mailbox_daemon.py)"));
    }

    let data_note = notes
        .iter()
        .find(|n| n.starts_with("Its data is still there"))
        .unwrap();
    for dir in [
        "~/.cache/orchestrate", "~/.config/orchestrate", "~/.local/share/monitor",
    ] {
        assert!(data_note.contains(dir), "{dir} missing in {data_note}");
    }
}

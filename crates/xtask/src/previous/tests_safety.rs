//! Regression tests for every rule of the safer `cargo xtask install` flow.

use std::cell::{Cell, RefCell};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::time::Duration;

use super::tests_copies::{TempArea, base_machine};
use crate::install::{RunMode, run};

fn write(base: &Path, rel: &str, content: &str) {
    let path = base.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

#[test]
fn copies_non_marker_setup_targets_once_before_edits_and_skips_when_setup_check_passes() {
    let area = TempArea::new("pre-setup-copies");
    let noop_home = area.root.join("noop-home");
    fs::create_dir_all(noop_home.join(".local/bin")).unwrap();
    write(
        &noop_home, ".claude/settings.json", "{\"model\": \"opus\"}\n",
    );
    let exec_noop =
        |_: RunMode, _: &str, _: &[&str]| -> Result<String, String> { Ok(String::new()) };
    let noop_machine = base_machine(&area, &noop_home, &exec_noop);
    assert!(run(&noop_machine).ok);
    assert!(!noop_machine.copies.exists());

    let home = area.root.join("home");
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    write(
        &home,
        ".claude/settings.json",
        "{\"model\": \"opus\", \"statusLine\": {\"command\": \"ork-fast statusline\"}}\n",
    );
    write(&home, ".claude.json", "{\"theme\": \"dark\"}\n");
    write(&home, ".codex/hooks.json", "{}\n");

    let setup_home_ref = &home;
    let exec_work = |_: RunMode, _: &str, args: &[&str]| -> Result<String, String> {
        if args == ["setup", "--check"] {
            return Err("needs setup".to_owned());
        }
        if args == ["setup"] {
            write(
                setup_home_ref,
                ".claude.json",
                "{\"mcpServers\": {\"ork\": {}}}\n",
            );
        }
        Ok(String::new())
    };
    let machine = base_machine(&area, &home, &exec_work);
    let rep = run(&machine);
    assert!(rep.ok, "{:?}", rep.problems);
    assert_eq!(
        fs::read_to_string(machine.copies.join("home/.claude/settings.json")).unwrap(),
        "{\"model\": \"opus\", \"statusLine\": {\"command\": \"ork-fast statusline\"}}\n"
    );
    assert_eq!(
        fs::read_to_string(machine.copies.join("home/.claude.json")).unwrap(),
        "{\"theme\": \"dark\"}\n"
    );
    assert_eq!(
        fs::read_to_string(machine.copies.join("home/.codex/hooks.json")).unwrap(),
        "{}\n"
    );

    let plain_home = area.root.join("plain-home");
    fs::create_dir_all(plain_home.join(".local/bin")).unwrap();
    write(
        &plain_home, ".claude/settings.json", "{\"model\": \"opus\"}\n",
    );
    let exec_plain = |_: RunMode, _: &str, args: &[&str]| -> Result<String, String> {
        if args == ["setup", "--check"] {
            return Err("missing".to_owned());
        }
        Ok(String::new())
    };
    let plain_rep = run(&base_machine(&area, &plain_home, &exec_plain));
    assert!(plain_rep.ok && plain_rep.copies_tilde.is_some());
    assert!(
        !plain_rep
            .left_for_you
            .iter()
            .any(|n| n.contains("Restart the sessions"))
    );
}

#[test]
fn backs_up_claude_config_dir_and_codex_home_and_aborts_cleanly_on_copy_error() {
    let area = TempArea::new("env-homes");
    let exec = |_: RunMode, _: &str, args: &[&str]| -> Result<String, String> {
        if args == ["setup", "--check"] {
            return Err("missing".to_owned());
        }
        Ok(String::new())
    };

    let usual_var_home = area.root.join("usual-var-home");
    fs::create_dir_all(usual_var_home.join(".local/bin")).unwrap();
    write(
        &usual_var_home, ".claude/.claude.json", "{\"inside\": true}\n",
    );
    write(&usual_var_home, ".claude.json", "{\"beside\": true}\n");
    let mut usual_var_machine = base_machine(&area, &usual_var_home, &exec);
    usual_var_machine.claude_home = Some(usual_var_home.join(".claude"));
    assert!(run(&usual_var_machine).ok);
    assert!(
        usual_var_machine
            .copies
            .join("home/.claude/.claude.json")
            .is_file()
    );
    assert!(!usual_var_machine.copies.join("home/.claude.json").exists());

    let home = area.root.join("home");
    let ext_claude = area.root.join("ext-claude");
    let in_home_codex = home.join("accounts/codex-work");
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    write(&ext_claude, "settings.json", "{\"custom\": true}\n");
    write(&ext_claude, ".claude.json", "{\"startups\": 3}\n");
    write(&in_home_codex, "hooks.json", "{\"hooks\": {}}\n");
    write(&in_home_codex, "config.toml", "model = \"gpt-6\"\n");

    let mut machine = base_machine(&area, &home, &exec);
    machine.claude_home = Some(ext_claude);
    machine.codex_home = Some(in_home_codex);
    let rep = run(&machine);
    assert!(rep.ok, "{:?}", rep.problems);
    assert_eq!(
        fs::read_to_string(machine.copies.join("claude-config-dir/settings.json")).unwrap(),
        "{\"custom\": true}\n"
    );
    assert_eq!(
        fs::read_to_string(machine.copies.join("home/accounts/codex-work/hooks.json")).unwrap(),
        "{\"hooks\": {}}\n"
    );
    assert!(rep.render().join("\n").contains("claude-config-dir/."));

    let bad_home = area.root.join("bad-home");
    let bad_claude = area.root.join("bad-claude");
    let secret = area.root.join("secret.json");
    fs::write(&secret, "{}").unwrap();
    fs::create_dir_all(bad_home.join(".local/bin")).unwrap();
    fs::create_dir_all(&bad_claude).unwrap();
    write(&bad_home, ".kiro/hooks/orkest-mailbox.json", "{}");
    write(&bad_claude, ".claude.json", "{}\n");
    symlink(&secret, bad_claude.join("settings.json")).unwrap();

    let mut bad_machine = base_machine(&area, &bad_home, &exec);
    bad_machine.claude_home = Some(bad_claude);
    let bad_rep = run(&bad_machine);
    assert!(!bad_rep.ok);
    assert_eq!(bad_rep.lines, Vec::<String>::new());
    assert!(!bad_home.join(".local/bin/ork").exists());
    assert!(bad_home.join(".kiro/hooks/orkest-mailbox.json").exists());
    assert!(!bad_machine.copies.exists());
}

#[test]
fn checks_launchctl_print_and_leaves_stuck_plist_and_stuck_daemon_unstopped() {
    let area = TempArea::new("checked-stops-stuck");
    let home = area.root.join("home");
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    for label in [
        "local.monitor.observer", "local.monitor.bar", "dev.loftshed.agent-mailbox",
    ] {
        write(
            &home,
            &format!("Library/LaunchAgents/{label}.plist"),
            "<plist/>",
        );
    }
    write(
        &home,
        ".cache/orchestrate/mailbox-daemon-v1/state.json",
        r#"{"pid": 5150}"#,
    );

    let exec_stuck = |_: RunMode, prog: &str, args: &[&str]| -> Result<String, String> {
        if prog == "id" && args == ["-u"] {
            return Ok("501\n".to_owned());
        }
        if prog == "launchctl" {
            return match args {
                ["bootout", _] => Err("bootout error".to_owned()),
                ["print", "gui/501/local.monitor.observer"] => Ok("still loaded\n".to_owned()),
                ["print", _] => Err("not found".to_owned()),
                _ => Ok(String::new()),
            };
        }
        if prog == "ps" {
            return Ok("python3 /opt/mailbox_daemon.py\n".to_owned());
        }
        Ok(String::new())
    };
    let mut stuck_machine = base_machine(&area, &home, &exec_stuck);
    stuck_machine.stop_timeout = Duration::from_millis(15);
    stuck_machine.stop_poll = Duration::from_millis(3);
    let rep = run(&stuck_machine);
    assert!(!rep.ok);
    assert!(
        !rep.lines
            .contains(&"stop     local.monitor.observer".to_owned())
    );
    assert!(
        home.join("Library/LaunchAgents/local.monitor.observer.plist")
            .is_file()
    );
    assert!(rep.lines.contains(&"stop     local.monitor.bar".to_owned()));
    assert!(
        !home
            .join("Library/LaunchAgents/local.monitor.bar.plist")
            .exists()
    );
    assert!(
        rep.lines
            .contains(&"stop     dev.loftshed.agent-mailbox".to_owned())
    );
    assert!(!rep.lines.contains(&"stop     mailbox_daemon.py".to_owned()));
    assert!(
        rep.problems
            .iter()
            .any(|p| p.contains("local.monitor.observer"))
    );
    assert!(rep.problems.iter().any(|p| p.contains("mailbox_daemon.py")));
}

#[test]
fn polls_ps_until_daemon_exits_and_never_overwrites_first_copy_during_later_edit() {
    let area = TempArea::new("delayed-stop-and-ro-copy");
    let home = area.root.join("home");
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    write(
        &home,
        ".cache/orchestrate/mailbox-daemon-v1/state.json",
        r#"{"pid": 5150}"#,
    );
    write(
        &home,
        ".claude/settings.json",
        "{\"statusLine\": {\"command\": \"ork-fast statusline\"}}\n",
    );
    fs::set_permissions(
        home.join(".claude/settings.json"),
        fs::Permissions::from_mode(0o444),
    )
    .unwrap();
    write(
        &home,
        ".zshrc",
        "# >>> orkest (managed) >>>\nsource ~/.config/orkest/shell.zsh\n# <<< orkest (managed) <<<\n",
    );

    let ps_left = Cell::new(3_usize);
    let locked_copy = RefCell::new(false);
    let copies = home.join(".local/state/ork-install/2026-12-24T05-06-07Z");
    let copies_ref = &copies;
    let exec = |_: RunMode, prog: &str, args: &[&str]| -> Result<String, String> {
        if args == ["setup", "--check"] {
            return Err("needs setup".to_owned());
        }
        if args == ["setup"] {
            assert!(copies_ref.join("home/.claude/settings.json").is_file());
            *locked_copy.borrow_mut() = true;
        }
        if prog == "ps" {
            let n = ps_left.get();
            if n > 0 {
                ps_left.set(n - 1);
                return Ok("python3 /opt/mailbox_daemon.py\n".to_owned());
            }
            return Err("gone".to_owned());
        }
        Ok(String::new())
    };
    let mut machine = base_machine(&area, &home, &exec);
    machine.copies.clone_from(&copies);
    let rep = run(&machine);
    assert!(rep.ok, "{:?}", rep.problems);
    assert!(*locked_copy.borrow());
    assert!(rep.lines.contains(&"stop     mailbox_daemon.py".to_owned()));
    assert!(
        rep.left_for_you.contains(
            &"Open new terminals: a shell that is open still has the previous start functions, which fail now."
                .to_owned()
        )
    );
}

#[test]
fn herdr_saved_state_and_preinstalled_adapter_rollback_follow_rules() {
    let area = TempArea::new("state-and-rollback");
    let home = area.root.join("home");
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    write(&home, ".config/herdr-app/.ork-manifest", "existing\n");
    write(
        &home,
        "Applications/Ork Quota.app/Contents/Info.plist",
        "<plist><dict><key>CFBundleIdentifier</key><string>ork.quota-bar</string></dict></plist>",
    );
    write(
        &home,
        ".config/herdr-app/layouts/orkest.json",
        "{\"id\": \"orkest\", \"panel\": {\"mod\": \"orkest\"}}\n",
    );
    write(
        &home,
        ".config/herdr-app/layouts/.state/orkest.json",
        "{\"id\": \"orkest\", \"mods\": {\"amp-orkest\": {\"width\": 300}}}\n",
    );
    write(
        &home,
        ".config/herdr-app/layouts/clean.json",
        "{\"id\": \"orkest\", \"panel\": {\"mod\": \"amp-orkest\"}}\n",
    );
    write(
        &home,
        ".config/herdr-app/layouts/.state/clean.json",
        "{\"id\": \"orkest\", \"panel\": {\"mod\": \"ork\"}}\n",
    );
    write(
        &home,
        ".config/herdr-app/layouts/untouched.json",
        "{\"id\": \"plain\", \"panel\": {\"mod\": \"files\"}}\n",
    );
    write(
        &home,
        ".config/herdr-app/layouts/.state/untouched.json",
        "{\"id\": \"plain\", \"panel\": {\"mod\": \"amp-orkest\"}}\n",
    );
    write(&home, ".zshrc", "export EDITOR=vim\n");

    let exec = |_: RunMode, _: &str, _: &[&str]| -> Result<String, String> { Ok(String::new()) };
    let machine = base_machine(&area, &home, &exec);
    let rep = run(&machine);
    assert!(rep.ok, "{:?}", rep.problems);
    assert!(
        !home
            .join(".config/herdr-app/layouts/.state/orkest.json")
            .exists()
    );
    assert!(
        machine
            .copies
            .join("home/.config/herdr-app/layouts/.state/orkest.json")
            .is_file()
    );
    assert!(
        home.join(".config/herdr-app/layouts/.state/clean.json")
            .is_file()
    );
    assert!(
        home.join(".config/herdr-app/layouts/.state/untouched.json")
            .is_file()
    );
    assert_eq!(rep.rollback_removes, Vec::<String>::new());
    let rendered = rep.render().join("\n");
    assert!(
        rendered.contains(
            "It brings the files back as they were at 2026-12-24 00:00:00 UTC. What changed in them since is lost."
        ),
        "{rendered}"
    );
    assert!(
        !rep.left_for_you
            .iter()
            .any(|n| n.contains("Open new terminals:"))
    );
}

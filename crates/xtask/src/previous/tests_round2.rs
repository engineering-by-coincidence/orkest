//! Regression tests for the six follow-up review rules.

use std::cell::{Cell, RefCell};
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::copies::Tracker;
use super::tests_copies::{TempArea, base_machine};
use crate::install::{Log, RunMode, run};
use crate::process::CmdError;

fn write(base: &Path, rel: &str, content: &str) {
    let path = base.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

#[test]
fn copies_stage_outside_restorable_trees_and_clean_up_temp_file_on_failure() {
    let area = TempArea::new("atomic-copies-hook");
    let home = area.root.join("home");
    fs::create_dir_all(&home).unwrap();
    let noop = |_: RunMode, _: &str, _: &[&str]| -> Result<String, CmdError> { Ok(String::new()) };
    let machine = base_machine(&area, &home, &noop);
    let tracker = Tracker::new(&machine);

    let dst = tracker
        .ensure_copy_parent(Path::new(".claude/settings.json"))
        .unwrap();
    let perms = fs::Permissions::from_mode(0o600);
    let saw_temp_outside_home = Cell::new(false);
    let err = tracker
        .write_copy_to_hooked(&dst, b"{\"model\":\"opus\"}\n", &perms, |temp, target| {
            assert_eq!(temp.parent(), Some(machine.copies.as_path()));
            assert!(temp.is_file());
            assert!(!target.exists());
            saw_temp_outside_home.set(true);
            Err(io::Error::new(io::ErrorKind::StorageFull, "disk full"))
        })
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::StorageFull);
    assert!(saw_temp_outside_home.get());
    assert!(!machine.copies.join("home/.claude/settings.json").exists());
    let root_entries: Vec<String> = fs::read_dir(&machine.copies)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(root_entries, ["home"]);
}

#[test]
fn edit_file_and_external_backup_leave_nothing_under_copies_home_on_rename_failure() {
    let area = TempArea::new("atomic-copies-edit");
    let home = area.root.join("home");
    fs::create_dir_all(&home).unwrap();
    let noop = |_: RunMode, _: &str, _: &[&str]| -> Result<String, CmdError> { Ok(String::new()) };
    let machine = base_machine(&area, &home, &noop);

    write(&home, ".zshrc", "export PATH=\"$HOME/.local/bin:$PATH\"\n");
    write(
        &home,
        ".claude/settings.json",
        "{\"statusLine\": {\"command\": \"ork-fast statusline\"}}\n",
    );
    write(
        &home,
        ".config/herdr/plugins.json",
        "{\"plugins\": [\"orkest.swarms\"]}\n",
    );

    let mut edit_tracker = Tracker::new(&machine);
    // Seed one completed copy first so `cleanup_unused_copies` keeps `machine.copies` alive,
    // proving failed subsequent copies remove their own `.tmp-*` staging files.
    edit_tracker
        .backup_before_external(Path::new(".zshrc"))
        .unwrap();
    assert!(machine.copies.join("home/.zshrc").is_file());

    fs::create_dir_all(machine.copies.join("home/.claude")).unwrap();
    fs::create_dir_all(machine.copies.join("home/.config/herdr")).unwrap();
    fs::set_permissions(
        machine.copies.join("home/.claude"),
        fs::Permissions::from_mode(0o555),
    )
    .unwrap();
    fs::set_permissions(
        machine.copies.join("home/.config/herdr"),
        fs::Permissions::from_mode(0o555),
    )
    .unwrap();

    let mut log = Log::default();
    assert!(
        !edit_tracker.edit_file(&mut log, Path::new(".claude/settings.json"), |_| {
            Ok(Some(("{}".to_owned(), vec!["statusLine".to_owned()])))
        })
    );
    assert!(
        edit_tracker
            .backup_before_external(Path::new(".config/herdr/plugins.json"))
            .is_err()
    );
    fs::set_permissions(
        machine.copies.join("home/.claude"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    fs::set_permissions(
        machine.copies.join("home/.config/herdr"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    assert_eq!(
        fs::read_dir(machine.copies.join("home/.claude"))
            .unwrap()
            .count(),
        0
    );
    assert_eq!(
        fs::read_dir(machine.copies.join("home/.config/herdr"))
            .unwrap()
            .count(),
        0
    );
    let leftover_temps: Vec<_> = fs::read_dir(&machine.copies)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(".tmp-"))
        .collect();
    assert_eq!(leftover_temps.len(), 0);
}

#[test]
fn rollback_includes_ork_setup_remove_only_when_setup_had_work_in_this_run() {
    let area = TempArea::new("conditional-setup-remove");
    let home = area.root.join("home");
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    write(&home, ".claude/settings.json", "{\"hooks\": {}}\n");
    write(&home, ".kiro/hooks/orkest-mailbox.json", "{}");

    // 1. Setup already current (`setup --check` exits 0), while Kiro hook is moved into copies:
    // rollback MUST omit `ork setup --remove` because `.claude/settings.json` has no copy here.
    let exec_current =
        |_: RunMode, _: &str, _: &[&str]| -> Result<String, CmdError> { Ok(String::new()) };
    let current_machine = base_machine(&area, &home, &exec_current);
    let current_rep = run(&current_machine);
    assert!(current_rep.ok);
    assert!(
        !current_machine
            .copies
            .join("home/.claude/settings.json")
            .exists()
    );
    let current_rendered = current_rep.render().join("\n");
    assert!(current_rendered.contains("To go back, run this here and then log in again:"));
    assert!(
        !current_rendered.contains("ork setup --remove"),
        "{current_rendered}"
    );
    assert!(
        current_rendered.contains("  cp -pPR "),
        "{current_rendered}"
    );

    // 2. When `setup --check` reports work to do, setup targets ARE copied and `ork setup --remove` IS printed.
    write(&home, ".kiro/hooks/orkest-mailbox.json", "{}");
    let exec_work = |_: RunMode, _: &str, args: &[&str]| -> Result<String, CmdError> {
        if args == ["--version"] {
            return Ok("ork 0.1.0\n".to_owned());
        }
        if args == ["setup", "--check"] {
            return Err(CmdError::exited(1, "outdated", ""));
        }
        Ok(String::new())
    };
    let mut work_machine = base_machine(&area, &home, &exec_work);
    work_machine.copies = home.join(".local/state/ork-install/2026-12-24T00-00-02Z");
    let work_rep = run(&work_machine);
    assert!(work_rep.ok);
    assert!(
        work_machine
            .copies
            .join("home/.claude/settings.json")
            .is_file()
    );
    let work_rendered = work_rep.render().join("\n");
    assert!(
        work_rendered.contains("  ork setup --remove\n  cp -pPR "),
        "{work_rendered}"
    );
}

#[test]
fn second_run_moves_saved_herdr_state_and_old_mods_even_when_layout_was_updated_on_first_run() {
    let area = TempArea::new("herdr-state-retry");
    let home = area.root.join("home");
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    write(
        &home,
        ".config/herdr-app/layouts/my-amp.json",
        "{\"id\": \"orkest\", \"panel\": {\"mod\": \"amp-orkest\"}}\n",
    );
    write(
        &home,
        ".config/herdr-app/layouts/.state/my-amp.json",
        "{\"id\": \"orkest\", \"panel\": {\"mod\": \"amp-orkest\"}}\n",
    );
    write(
        &home,
        ".config/herdr-app/mods/amp-orkest/.orkest-managed.json",
        "{}",
    );

    // Block moving `.state/my-amp.json` on Run 1 by making `.state` read-only.
    let state_dir = home.join(".config/herdr-app/layouts/.state");
    fs::set_permissions(&state_dir, fs::Permissions::from_mode(0o555)).unwrap();

    let exec = |_: RunMode, _: &str, args: &[&str]| -> Result<String, CmdError> {
        if args == ["--version"] {
            return Ok("ork 0.1.0\n".to_owned());
        }
        Ok(String::new())
    };
    let run1_rep = run(&base_machine(&area, &home, &exec));
    assert!(!run1_rep.ok);
    assert!(
        fs::read_to_string(home.join(".config/herdr-app/layouts/my-amp.json"))
            .unwrap()
            .contains("\"ork-amp\"")
    );
    assert!(
        home.join(".config/herdr-app/mods/amp-orkest/.orkest-managed.json")
            .is_file()
    );

    // Restore permissions and run again: `my-amp.json` is NOT changed in Run 2, yet `.state/my-amp.json`
    // is still inspected and moved, allowing `mods/amp-orkest` to be removed.
    fs::set_permissions(&state_dir, fs::Permissions::from_mode(0o755)).unwrap();
    let mut run2_machine = base_machine(&area, &home, &exec);
    run2_machine.copies = home.join(".local/state/ork-install/2026-12-24T00-00-09Z");
    let run2_rep = run(&run2_machine);
    assert!(run2_rep.ok, "{:?}", run2_rep.problems);
    assert!(
        !run2_rep
            .lines
            .iter()
            .any(|l| l.contains("layouts/my-amp.json"))
    );
    assert!(
        run2_rep
            .lines
            .contains(&"move     ~/.config/herdr-app/layouts/.state/my-amp.json".to_owned())
    );
    assert!(
        !home
            .join(".config/herdr-app/layouts/.state/my-amp.json")
            .exists()
    );
    assert!(!home.join(".config/herdr-app/mods/amp-orkest").exists());
}

#[test]
fn launchctl_check_error_keeps_plist_and_skips_stopping_mail_daemon() {
    let area = TempArea::new("launchctl-check-errors");
    let home = area.root.join("home");
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    write(
        &home,
        "Library/LaunchAgents/local.monitor.bar.plist",
        "<plist/>",
    );
    write(
        &home,
        "Library/LaunchAgents/dev.loftshed.agent-mailbox.plist",
        "<plist/>",
    );
    write(
        &home,
        ".cache/orchestrate/mailbox-daemon-v1/state.json",
        r#"{"pid": 8080}"#,
    );

    let calls = RefCell::new(Vec::<String>::new());
    let exec_bad_launchctl = |_: RunMode, prog: &str, args: &[&str]| -> Result<String, CmdError> {
        calls
            .borrow_mut()
            .push(format!("{prog} {}", args.join(" ")));
        if prog == "id" && args == ["-u"] {
            return Ok("501\n".to_owned());
        }
        if prog == "launchctl" && args.first() == Some(&"print") {
            return if args == ["print", "gui/501/local.monitor.bar"] {
                Err(CmdError::exited(1, "", "Bootstrap failed"))
            } else {
                Err(CmdError::failed("No such file or directory"))
            };
        }
        Ok(String::new())
    };
    let rep = run(&base_machine(&area, &home, &exec_bad_launchctl));
    assert!(!rep.ok);
    assert!(
        home.join("Library/LaunchAgents/local.monitor.bar.plist")
            .is_file()
    );
    assert!(
        home.join("Library/LaunchAgents/dev.loftshed.agent-mailbox.plist")
            .is_file()
    );
    assert!(!rep.lines.iter().any(|l| l.starts_with("stop ")));
    assert!(
        !calls
            .borrow()
            .iter()
            .any(|c| c.starts_with("ps ") || c.starts_with("kill "))
    );
}

#[test]
fn ps_check_errors_are_reported_instead_of_counting_daemon_as_gone() {
    let area = TempArea::new("ps-check-errors");
    let home = area.root.join("home");
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    write(
        &home,
        "Library/LaunchAgents/dev.loftshed.agent-mailbox.plist",
        "<plist/>",
    );
    write(
        &home,
        ".cache/orchestrate/mailbox-daemon-v1/state.json",
        r#"{"pid": 8080}"#,
    );

    let ps_calls = Cell::new(0_u8);
    let exec_bad_ps = |_: RunMode, prog: &str, args: &[&str]| -> Result<String, CmdError> {
        if args == ["--version"] {
            return Ok("ork 0.1.0\n".to_owned());
        }
        if prog == "id" && args == ["-u"] {
            return Ok("501\n".to_owned());
        }
        if prog == "launchctl" && args.first() == Some(&"print") {
            return Err(CmdError::exited(113, "", "Could not find service"));
        }
        if prog == "ps" {
            let n = ps_calls.get();
            ps_calls.set(n + 1);
            return if n == 0 {
                Err(CmdError::exited(1, "", "ps: illegal option"))
            } else {
                Err(CmdError::failed("No such file or directory"))
            };
        }
        Ok(String::new())
    };
    let mut m1 = base_machine(&area, &home, &exec_bad_ps);
    m1.copies = home.join(".local/state/ork-install/2026-12-24T00-00-10Z");
    let rep1 = run(&m1);
    assert!(!rep1.ok);
    assert!(
        rep1.problems
            .iter()
            .any(|p| p.contains("mailbox_daemon.py") && p.contains("illegal option")),
        "{:?}",
        rep1.problems
    );
    assert!(
        !rep1
            .lines
            .contains(&"stop     mailbox_daemon.py".to_owned())
    );
    let mut m2 = base_machine(&area, &home, &exec_bad_ps);
    m2.copies = home.join(".local/state/ork-install/2026-12-24T00-00-11Z");
    let rep2 = run(&m2);
    assert!(!rep2.ok);
    assert!(
        rep2.problems
            .iter()
            .any(|p| p.contains("mailbox_daemon.py") && p.contains("No such file")),
        "{:?}",
        rep2.problems
    );
}

#[test]
fn failed_setup_appends_end_of_report_summary_of_what_remains_and_how_to_rerun() {
    let area = TempArea::new("failed-setup-end-note");
    let home = area.root.join("home");
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    write(
        &home,
        "Library/LaunchAgents/dev.loftshed.agent-mailbox.plist",
        "<plist/>",
    );

    let exec_fail = |_: RunMode, _: &str, args: &[&str]| -> Result<String, CmdError> {
        if args == ["setup", "--check"] || args == ["setup"] {
            return Err(CmdError::exited(1, "", "setup failed"));
        }
        Ok(String::new())
    };
    let rep = run(&base_machine(&area, &home, &exec_fail));
    assert!(!rep.ok);
    let rendered = rep.render();
    let last = rendered.last().unwrap();
    assert_eq!(
        last,
        "Not done yet: setting up the harnesses (ork setup) and stopping the previous mail service. Fix what failed above and run cargo xtask install again. That run makes copies of its own: to go back after it, copy those back first and these last."
    );

    fs::remove_file(home.join("Library/LaunchAgents/dev.loftshed.agent-mailbox.plist")).unwrap();
    let exec_fail_update = |_: RunMode, _: &str, args: &[&str]| -> Result<String, CmdError> {
        if args == ["--version"] {
            return Ok("ork 0.1.0\n".to_owned());
        }
        if args == ["setup", "--check"] || args == ["setup"] {
            return Err(CmdError::exited(1, "", "setup failed"));
        }
        Ok(String::new())
    };
    let mut desktop_machine = base_machine(&area, &home, &exec_fail_update);
    desktop_machine.desktop = true;
    let rep2 = run(&desktop_machine);
    assert!(!rep2.ok);
    assert_eq!(
        rep2.render().last().map(String::as_str),
        Some(
            "Not done yet: setting up the harnesses (ork setup). Fix what failed above and run cargo xtask install --desktop again. That run makes copies of its own: to go back after it, copy those back first and these last."
        )
    );
}

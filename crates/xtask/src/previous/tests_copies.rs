//! Tests for pre-flight guards, backup copies, symlink handling, concurrent writes and errors.

use std::cell::RefCell;
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::copies::Tracker;
use super::leftovers::found_command_words;
use crate::install::{ExecFn, Log, Machine, RunMode, run, utc_timestamp};
use crate::process::CmdError;

static COUNTER: AtomicUsize = AtomicUsize::new(1);

pub(super) struct TempArea {
    pub(super) root: PathBuf,
}

impl TempArea {
    pub(super) fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("xtask-install-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }
}

impl Drop for TempArea {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub(super) fn base_machine<'a>(area: &TempArea, home: &Path, exec: ExecFn<'a>) -> Machine<'a> {
    let target_dir = area.root.join("target");
    let built_ork = target_dir.join("release/ork");
    if !built_ork.exists() {
        fs::create_dir_all(built_ork.parent().unwrap()).unwrap();
        fs::write(&built_ork, b"\x7fELF-fake-ork-binary-v1").unwrap();
    }
    Machine {
        home: home.to_path_buf(),
        claude_home: None,
        codex_home: None,
        path: OsString::from(home.join(".local/bin")),
        cargo: "cargo".to_owned(),
        target_dir,
        built_ork,
        is_mac: true,
        copies: home.join(".local/state/ork-install/2026-12-24T00-00-00Z"),
        is_check: false,
        desktop: false,
        stop_timeout: Duration::from_millis(20),
        stop_poll: Duration::from_millis(2),
        exec,
    }
}

#[test]
fn stops_before_changing_anything_when_path_foreign_ork_or_build_fails() {
    let area = TempArea::new("preflight");
    let home = area.root.join("home");
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    fs::create_dir_all(home.join(".kiro/hooks")).unwrap();
    fs::write(home.join(".kiro/hooks/orkest-mailbox.json"), "{}").unwrap();

    let calls = RefCell::new(Vec::<String>::new());
    let exec_ok = |_: RunMode, prog: &str, args: &[&str]| -> Result<String, CmdError> {
        calls
            .borrow_mut()
            .push(format!("{prog} {}", args.join(" ")));
        Ok(String::new())
    };

    let mut machine = base_machine(&area, &home, &exec_ok);
    machine.path = OsString::from("/usr/bin:/bin");
    let rep = run(&machine);
    assert!(!rep.ok && rep.problems[0].contains("PATH"));
    assert_eq!(*calls.borrow(), Vec::<String>::new());

    fs::write(
        home.join(".local/bin/ork"),
        b"#!/bin/sh\necho foreign 1.0\n",
    )
    .unwrap();
    let exec_foreign = |_: RunMode, prog: &str, args: &[&str]| -> Result<String, CmdError> {
        if args == ["--version"] {
            return Ok("foreign-ork 2.1\n".to_owned());
        }
        Err(format!("unexpected call: {prog}").into())
    };
    let rep = run(&base_machine(&area, &home, &exec_foreign));
    assert!(!rep.ok && rep.problems[0].contains("another program"));

    fs::remove_file(home.join(".local/bin/ork")).unwrap();
    let seen_cargo = RefCell::new(Vec::<String>::new());
    let exec_fail_build = |_: RunMode, prog: &str, args: &[&str]| -> Result<String, CmdError> {
        if prog == "cargo" {
            *seen_cargo.borrow_mut() = args.iter().map(|s| (*s).to_owned()).collect();
            return Err("compile error".into());
        }
        Ok(String::new())
    };
    let machine = base_machine(&area, &home, &exec_fail_build);
    let rep = run(&machine);
    assert!(!rep.ok);
    assert!(seen_cargo.borrow().contains(&"--target-dir".to_owned()));
    assert!(
        seen_cargo
            .borrow()
            .contains(&machine.target_dir.to_string_lossy().into_owned())
    );
    assert!(home.join(".kiro/hooks/orkest-mailbox.json").exists());
}

#[test]
fn blocked_copies_directory_leaves_old_ork_and_home_completely_untouched() {
    let area = TempArea::new("blocked-copies");
    let home = area.root.join("home");
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    fs::create_dir_all(home.join(".kiro/hooks")).unwrap();
    fs::write(home.join(".kiro/hooks/orkest-mailbox.json"), "{}").unwrap();
    symlink("/opt/old/ork.mjs", home.join(".local/bin/ork")).unwrap();
    fs::create_dir_all(home.join(".local/state")).unwrap();
    fs::write(home.join(".local/state/ork-install"), "blocker").unwrap();

    let exec_ok =
        |_: RunMode, _: &str, _: &[&str]| -> Result<String, CmdError> { Ok(String::new()) };
    let rep = run(&base_machine(&area, &home, &exec_ok));
    assert!(!rep.ok);
    assert_eq!(
        fs::read_link(home.join(".local/bin/ork"))
            .unwrap()
            .to_string_lossy(),
        "/opt/old/ork.mjs"
    );
    let bin_entries: Vec<_> = fs::read_dir(home.join(".local/bin"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(bin_entries, ["ork"]);
    assert!(home.join(".kiro/hooks/orkest-mailbox.json").exists());

    // If renaming `.ork-new-<pid>` into place fails after moving the old `ork`, the old `ork` is
    // moved back, the temporary binary is deleted, and unused copies are cleaned up.
    fs::remove_file(home.join(".local/state/ork-install")).unwrap();
    let machine = base_machine(&area, &home, &exec_ok);
    let mut log = Log::default();
    let mut migration = super::begin(&machine);
    let mut call_index = 0;
    let res = crate::install::place_ork_first(
        &machine,
        &mut migration,
        &mut log,
        crate::install::ExistingOrk::Previous,
        |from, to| {
            call_index += 1;
            if call_index == 1 {
                Err(std::io::Error::other("simulated rename failure"))
            } else {
                fs::rename(from, to)
            }
        },
    );
    assert!(res.is_err());
    assert_eq!(
        fs::read_link(home.join(".local/bin/ork"))
            .unwrap()
            .to_string_lossy(),
        "/opt/old/ork.mjs"
    );
    let bin_after: Vec<_> = fs::read_dir(home.join(".local/bin"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(bin_after, ["ork"]);
    assert!(!machine.copies.exists());
}

#[test]
fn failed_rollback_keeps_copies_and_reports_where_previous_ork_is() {
    let area = TempArea::new("failed-rollback");
    let home = area.root.join("home");
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    symlink("/opt/old/ork.mjs", home.join(".local/bin/ork")).unwrap();

    let exec_ok =
        |_: RunMode, _: &str, _: &[&str]| -> Result<String, CmdError> { Ok(String::new()) };
    let machine = base_machine(&area, &home, &exec_ok);
    let mut log = Log::default();
    let mut migration = super::begin(&machine);
    let err = crate::install::place_ork_first(
        &machine,
        &mut migration,
        &mut log,
        crate::install::ExistingOrk::Previous,
        |_, _| Err(std::io::Error::other("disk error")),
    )
    .unwrap_err();

    assert_eq!(
        err,
        "~/.local/bin/ork: disk error; the previous one is at ~/.local/state/ork-install/2026-12-24T00-00-00Z/home/.local/bin/ork"
    );
    assert!(machine.copies.exists());
    assert_eq!(
        fs::read_link(machine.copies.join("home/.local/bin/ork"))
            .unwrap()
            .to_string_lossy(),
        "/opt/old/ork.mjs"
    );
    let bin_left: Vec<_> = fs::read_dir(home.join(".local/bin"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(bin_left.is_empty(), "{bin_left:?}");
}

#[test]
fn symlinks_including_directory_symlinks_resolve_inside_home_and_refuse_outside_home() {
    let area = TempArea::new("symlinks");
    let home = area.root.join("home");
    let outside = area.root.join("outside");
    fs::create_dir_all(home.join("dotfiles/claude/commands")).unwrap();
    fs::create_dir_all(home.join(".gemini")).unwrap();
    fs::create_dir_all(outside.join("claude/commands")).unwrap();

    // ~/.claude is itself a directory symlink into ~/dotfiles/claude.
    fs::write(
        home.join("dotfiles/claude/commands/swarm.md"),
        "orkest swarm\n",
    )
    .unwrap();
    symlink("dotfiles/claude", home.join(".claude")).unwrap();

    // ~/.claude-ext is a directory symlink pointing OUTSIDE ~.
    fs::write(outside.join("claude/commands/swarm.md"), "orkest swarm\n").unwrap();
    symlink(outside.join("claude"), home.join(".claude-ext")).unwrap();

    let dot_claude = home.join("dotfiles/claude.json");
    fs::write(
        &dot_claude,
        "{\n  \"mcpServers\": {\n    \"monitor\": {\"command\": \"/opt/bin/monitor\"}\n  }\n}\n",
    )
    .unwrap();
    fs::set_permissions(&dot_claude, fs::Permissions::from_mode(0o640)).unwrap();
    symlink("dotfiles/claude.json", home.join(".claude.json")).unwrap();

    let outside_gemini = outside.join("gemini.json");
    let outside_original = "{\"mcpServers\": {\"monitor\": {\"command\": \"/opt/bin/monitor\"}}}\n";
    fs::write(&outside_gemini, outside_original).unwrap();
    symlink(&outside_gemini, home.join(".gemini/settings.json")).unwrap();

    let target_not_to_clobber = home.join("dotfiles/keep.txt");
    fs::write(&target_not_to_clobber, "untouched-target\n").unwrap();
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    symlink(&target_not_to_clobber, home.join(".local/bin/ork")).unwrap();

    let exec = |_: RunMode, _: &str, args: &[&str]| -> Result<String, CmdError> {
        if args == ["--version"] {
            return Ok("ork 0.1.0\n".to_owned());
        }
        if args == ["setup", "--check"] {
            return Err("outdated".into());
        }
        Ok(String::new())
    };
    let machine = base_machine(&area, &home, &exec);
    let rep = run(&machine);
    assert!(!rep.ok);
    assert!(
        rep.problems
            .iter()
            .any(|p| p.contains("~/.gemini/settings.json") && p.contains("outside ~"))
    );
    assert!(
        rep.problems
            .iter()
            .any(|p| p.contains("~/.claude-ext/commands/swarm.md") && p.contains("outside ~"))
    );

    // Moved item inside symlinked ~/.claude landed under copies/home/dotfiles/claude/..., NOT copies/home/.claude!
    assert!(
        machine
            .copies
            .join("home/dotfiles/claude/commands/swarm.md")
            .is_file()
    );
    assert!(!machine.copies.join("home/.claude").exists());
    assert!(outside.join("claude/commands/swarm.md").is_file());

    assert!(
        fs::symlink_metadata(home.join(".claude.json"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read_to_string(&dot_claude).unwrap(),
        "{\n  \"mcpServers\": {}\n}\n"
    );
    assert!(machine.copies.join("home/dotfiles/claude.json").is_file());
    assert_eq!(
        fs::read_to_string(&outside_gemini).unwrap(),
        outside_original
    );
    assert_eq!(
        fs::read_to_string(&target_not_to_clobber).unwrap(),
        "untouched-target\n"
    );
}

#[test]
fn retries_concurrent_writes_and_aborts_when_busy_or_without_backup_copy() {
    let area = TempArea::new("concurrent");
    let home = area.root.join("home");
    fs::create_dir_all(&home).unwrap();
    let target = home.join("settings.json");
    fs::write(&target, "{\"a\": 1, \"drop\": 2}\n").unwrap();

    let noop = |_: RunMode, _: &str, _: &[&str]| -> Result<String, CmdError> { Ok(String::new()) };
    let machine = base_machine(&area, &home, &noop);
    let mut tracker = Tracker::new(&machine);
    let mut log = Log::default();

    assert!(tracker.edit_file_hooked(
        &mut log,
        Path::new("settings.json"),
        |text| {
            let Some((after, names)) = super::json::cut_at(text, &[], |k, _| k == "drop") else {
                return Err("bad json".to_owned());
            };
            Ok((!names.is_empty()).then_some((after, names)))
        },
        |attempt| {
            if attempt == 0 {
                fs::write(&target, "{\"a\": 99, \"drop\": 2}\n").unwrap();
            }
        },
    ));
    assert!(log.problems.is_empty(), "{:?}", log.problems);
    assert_eq!(fs::read_to_string(&target).unwrap(), "{\"a\": 99}\n");
    assert_eq!(
        fs::read_to_string(machine.copies.join("home/settings.json")).unwrap(),
        "{\"a\": 99, \"drop\": 2}\n"
    );

    let busy_home = area.root.join("busy-home");
    fs::create_dir_all(&busy_home).unwrap();
    let busy_file = busy_home.join("busy.json");
    fs::write(&busy_file, "{\"drop\": 0}\n").unwrap();
    let busy_machine = base_machine(&area, &busy_home, &noop);
    let mut busy_tracker = Tracker::new(&busy_machine);
    let mut busy_log = Log::default();
    assert!(!busy_tracker.edit_file_hooked(
        &mut busy_log,
        Path::new("busy.json"),
        |_| Ok(Some(("{}".to_owned(), vec!["drop".to_owned()]))),
        |attempt| {
            fs::write(&busy_file, format!("{{\"drop\": {}}}\n", attempt + 1)).unwrap();
        },
    ));
    assert!(busy_log.problems[0].contains("another program keeps changing it"));
    assert_eq!(fs::read_to_string(&busy_file).unwrap(), "{\"drop\": 5}\n");
    assert!(!busy_machine.copies.exists());
}

#[test]
fn command_word_scanner_respects_word_boundaries_and_timestamps_format_utc() {
    let sample = "Check work progress, network policy, fork update and ork2 chief, \
                  but flag `/bin/ork chief`, `ork progress`, run_agent.py and observe.mjs.";
    assert_eq!(
        found_command_words(sample),
        ["run_agent.py", "observe.mjs", "ork chief", "ork progress"]
    );
    assert_eq!(utc_timestamp(0), "1970-01-01T00-00-00Z");
    assert_eq!(utc_timestamp(1_798_067_156), "2026-12-23T23-05-56Z");
}

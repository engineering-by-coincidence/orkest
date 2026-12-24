//! Building `ork`, installing it into `~/.local/bin/ork` and setting up the machine.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process as sys_process;
use std::time::Duration;

use crate::console::say;
use crate::context::Context;
#[cfg(test)]
pub(crate) use crate::install_report::utc_timestamp;
pub(crate) use crate::install_report::{Log, Report};
use crate::install_report::{
    copies_tilde_path, copies_utc_time, format_incomplete_note, unique_copies_dir,
};
use crate::previous;
use crate::process::{self, CmdError};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Options {
    pub(crate) is_check: bool,
    pub(crate) desktop: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RunMode {
    Capture,
    Attached,
    Quiet,
}

pub(crate) type ExecFn<'a> = &'a dyn Fn(RunMode, &str, &[&str]) -> Result<String, CmdError>;

pub(crate) struct Machine<'a> {
    pub(crate) home: PathBuf,
    pub(crate) claude_home: Option<PathBuf>,
    pub(crate) codex_home: Option<PathBuf>,
    pub(crate) path: OsString,
    pub(crate) cargo: String,
    pub(crate) target_dir: PathBuf,
    pub(crate) built_ork: PathBuf,
    pub(crate) is_mac: bool,
    pub(crate) copies: PathBuf,
    pub(crate) is_check: bool,
    pub(crate) desktop: bool,
    pub(crate) stop_timeout: Duration,
    pub(crate) stop_poll: Duration,
    pub(crate) exec: ExecFn<'a>,
}

impl Machine<'_> {
    pub(crate) fn call(&self, program: &str, arguments: &[&str]) -> Option<String> {
        (self.exec)(RunMode::Capture, program, arguments).ok()
    }

    pub(crate) fn inspect(&self, program: &str, arguments: &[&str]) -> Result<String, CmdError> {
        (self.exec)(RunMode::Capture, program, arguments)
    }

    pub(crate) fn run_attached(&self, program: &str, arguments: &[&str]) -> bool {
        (self.exec)(RunMode::Attached, program, arguments).is_ok()
    }

    pub(crate) fn run_quiet(&self, program: &str, arguments: &[&str]) -> Result<(), String> {
        (self.exec)(RunMode::Quiet, program, arguments)
            .map(|_| ())
            .map_err(|err| err.detail())
    }
}

pub(crate) fn parse_options(args: &[&str]) -> Option<Options> {
    let mut options = Options::default();
    for &arg in args {
        match arg {
            "--check" => options.is_check = true,
            "--desktop" => options.desktop = true,
            _ => return None,
        }
    }
    Some(options)
}

pub(crate) fn command(context: &Context, options: Options) -> bool {
    let Some(home) = context.user_home.clone() else {
        say("error: HOME is not set");
        return false;
    };
    let copies = unique_copies_dir(&home);
    let cargo = context.cargo.to_string_lossy().into_owned();
    let target_dir = context.root.join("target");
    let exec = |mode: RunMode, program: &str, arguments: &[&str]| {
        exec_real(context, &cargo, mode, program, arguments)
    };
    let machine = Machine {
        built_ork: target_dir.join("release/ork"),
        target_dir,
        claude_home: context.claude_home.clone(),
        codex_home: context.codex_home.clone(),
        path: context.path.clone(),
        cargo: cargo.clone(),
        is_mac: cfg!(target_os = "macos"),
        copies,
        is_check: options.is_check,
        desktop: options.desktop,
        // launchd kills a service that does not end by itself after some seconds.
        stop_timeout: Duration::from_secs(20),
        stop_poll: Duration::from_millis(100),
        home,
        exec: &exec,
    };
    let report = run(&machine);
    for line in report.render() {
        say(&line);
    }
    report.ok
}

fn exec_real(
    context: &Context,
    cargo: &str,
    mode: RunMode,
    program: &str,
    arguments: &[&str],
) -> Result<String, CmdError> {
    match mode {
        RunMode::Capture | RunMode::Quiet => process::run_checked(context, program, arguments),
        RunMode::Attached => {
            let without = if program == cargo {
                context.cargo_without.as_slice()
            } else {
                &[]
            };
            process::run_without(context, program, arguments, &[], without)
                .then(String::new)
                .ok_or_else(|| CmdError::failed(String::new()))
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum ExistingOrk {
    None,
    Previous,
    Ours,
}

pub(crate) fn run(machine: &Machine<'_>) -> Report {
    let bin_dir = machine.home.join(".local/bin");
    if !is_on_path(&bin_dir, &machine.path) {
        return Report::fatal(
            "~/.local/bin is not on PATH; add export PATH=\"$HOME/.local/bin:$PATH\" to your shell configuration",
            machine.is_check,
        );
    }
    let ork_bin = bin_dir.join("ork");
    let existing = match classify_existing_ork(machine, &ork_bin) {
        Ok(state) => state,
        Err(message) => return Report::fatal(message, machine.is_check),
    };
    if !machine.is_check && !build_ork(machine) {
        return Report::fatal(
            "cargo build --release --locked --package ork failed",
            machine.is_check,
        );
    }

    let setup_has_work = machine.is_check
        || machine
            .run_quiet(&machine.built_ork.to_string_lossy(), &["setup", "--check"])
            .is_err();
    let mut migration = previous::begin(machine);
    if setup_has_work && let Err(reason) = migration.backup_setup_targets() {
        return Report::fatal(reason, machine.is_check);
    }

    let mut log = Log::default();
    if let Err(msg) = place_ork_first(machine, &mut migration, &mut log, existing, |from, to| {
        fs::rename(from, to)
    }) {
        return Report::fatal(msg, machine.is_check);
    }

    migration.take_out_before_setup(&mut log);
    let setup_ok = run_setup_step(machine, &mut log, &ork_bin);
    if setup_ok {
        migration.stop_mail_service(&mut log);
    }

    let mut rollback_removes = Vec::new();
    let (herdr_remove, herdr_failed) =
        install_herdr_step(machine, &mut log, &mut migration, &ork_bin);
    if herdr_remove {
        rollback_removes.push("adapters/herdr/install.sh".to_owned());
    }
    let (quota_remove, quota_failed) =
        install_quota_step(machine, &mut log, migration.had_quota_display(), &ork_bin);
    if let Some(script) = quota_remove {
        rollback_removes.push(script.to_owned());
    }

    let incomplete_note = (!setup_ok).then(|| {
        let mut items = vec!["setting up the harnesses (ork setup)"];
        if migration.has_pending_mail_service() {
            items.push("stopping the previous mail service");
        }
        if herdr_failed {
            items.push("installing the Herdr integration");
        }
        if quota_failed {
            items.push("installing the quota display");
        }
        format_incomplete_note(&items, machine.desktop)
    });
    finish_report(
        machine, log, &migration, existing, setup_has_work, rollback_removes, incomplete_note,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "collects the final report fields from the single install run"
)]
fn finish_report(
    machine: &Machine<'_>,
    log: Log,
    migration: &previous::Migration<'_>,
    existing: ExistingOrk,
    setup_has_work: bool,
    rollback_removes: Vec<String>,
    incomplete_note: Option<String>,
) -> Report {
    let copies_tilde = copies_tilde_path(
        &machine.home,
        &machine.copies,
        machine.is_check,
        migration.copied_any(),
    );
    let copies_utc = copies_tilde
        .as_ref()
        .map(|_| copies_utc_time(&machine.copies));
    let extra_rollback_copies = copies_tilde
        .as_deref()
        .map_or_default(|tilde| migration.extra_rollback_copies(tilde));
    Report {
        ok: log.problems.is_empty(),
        lines: log.lines,
        problems: log.problems,
        copies_tilde,
        copies_utc,
        rollback_setup: setup_has_work,
        extra_rollback_copies,
        rollback_removes,
        left_for_you: migration.left_for_you(existing == ExistingOrk::Ours),
        incomplete_note,
        is_check: machine.is_check,
    }
}

fn classify_existing_ork(
    machine: &Machine<'_>,
    ork_bin: &Path,
) -> Result<ExistingOrk, &'static str> {
    if fs::symlink_metadata(ork_bin).is_err() {
        return Ok(ExistingOrk::None);
    }
    if previous::is_ork_command(ork_bin) {
        return Ok(ExistingOrk::Previous);
    }
    match machine.call(&ork_bin.to_string_lossy(), &["--version"]) {
        Some(ver) if ver.starts_with("ork ") => Ok(ExistingOrk::Ours),
        _ => Err("~/.local/bin/ork is already installed and belongs to another program"),
    }
}

fn build_ork(machine: &Machine<'_>) -> bool {
    let target = machine.target_dir.to_string_lossy();
    let args = [
        "build", "--release", "--locked", "--package", "ork", "--target-dir", &target,
    ];
    machine.run_attached(&machine.cargo, &args) && machine.built_ork.is_file()
}

pub(crate) fn place_ork_first(
    machine: &Machine<'_>,
    migration: &mut previous::Migration<'_>,
    log: &mut Log,
    existing: ExistingOrk,
    mut rename_fn: impl FnMut(&Path, &Path) -> io::Result<()>,
) -> Result<(), String> {
    let bin_dir = machine.home.join(".local/bin");
    let ork_bin = bin_dir.join("ork");
    let staged = if machine.is_check {
        None
    } else {
        Some(
            stage_new_binary(&bin_dir, &machine.built_ork)
                .inspect_err(|_| migration.discard_pre_change_copies())
                .map_err(|e| format!("~/.local/bin/ork: {e}"))?,
        )
    };
    let cleanup = |staged: &Option<(PathBuf, bool)>| {
        if let Some((path, created)) = staged {
            let _ = fs::remove_file(path);
            if *created {
                let _ = fs::remove_dir(&bin_dir);
            }
        }
    };
    let moved_prev = if existing == ExistingOrk::Previous {
        migration.prepare_ork_replacement().inspect_err(|_| {
            cleanup(&staged);
            migration.discard_pre_change_copies();
        })?
    } else {
        None
    };
    if let Some((temp_path, _)) = &staged
        && let Err(err) = rename_fn(temp_path, &ork_bin)
    {
        cleanup(&staged);
        if let Some(moved) = &moved_prev
            && let Err(where_prev) = migration.rollback_ork_replacement(moved, &mut rename_fn)
        {
            return Err(format!(
                "~/.local/bin/ork: {err}; the previous one is at {where_prev}"
            ));
        }
        migration.discard_pre_change_copies();
        return Err(format!("~/.local/bin/ork: {err}"));
    }
    if existing == ExistingOrk::Previous {
        migration.finish_ork_replacement(log, moved_prev.as_ref());
    }
    log.action("install", "~/.local/bin/ork");
    Ok(())
}

fn stage_new_binary(bin_dir: &Path, built_ork: &Path) -> io::Result<(PathBuf, bool)> {
    let created_dir = !bin_dir.exists();
    fs::create_dir_all(bin_dir)?;
    let temp = bin_dir.join(format!(".ork-new-{}", sys_process::id()));
    let _ = fs::remove_file(&temp);
    let write_res = (|| -> io::Result<()> {
        let bytes = fs::read(built_ork)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o755)
            .open(&temp)?;
        file.write_all(&bytes)?;
        file.set_permissions(fs::Permissions::from_mode(0o755))?;
        file.sync_all()
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&temp);
        if created_dir {
            let _ = fs::remove_dir(bin_dir);
        }
        return Err(err);
    }
    Ok((temp, created_dir))
}

fn run_setup_step(machine: &Machine<'_>, log: &mut Log, ork_bin: &Path) -> bool {
    if machine.is_check || machine.run_attached(&ork_bin.to_string_lossy(), &["setup"]) {
        log.action("setup", "~/.local/bin/ork");
        true
    } else {
        log.problem("~/.local/bin/ork setup failed");
        false
    }
}

fn install_herdr_step(
    machine: &Machine<'_>,
    log: &mut Log,
    migration: &mut previous::Migration<'_>,
    ork_bin: &Path,
) -> (bool, bool) {
    let herdr_app = machine.home.join(".config/herdr-app");
    if !herdr_app.is_dir() {
        return (false, false);
    }
    let was_installed = fs::symlink_metadata(herdr_app.join(".ork-manifest")).is_ok();
    if machine.is_check {
        log.action("install", "~/.config/herdr-app");
        migration.migrate_herdr_desktop(log);
        return (false, false);
    }
    let ork_str = ork_bin.to_string_lossy();
    let failed = match machine.run_quiet("sh", &["adapters/herdr/install.sh", "--ork", &ork_str]) {
        Ok(()) => {
            log.action("install", "~/.config/herdr-app");
            migration.migrate_herdr_desktop(log);
            false
        }
        Err(detail) => {
            log.problem(&format_script_failure("adapters/herdr/install.sh", &detail));
            true
        }
    };
    (!was_installed, failed)
}

fn install_quota_step(
    machine: &Machine<'_>,
    log: &mut Log,
    had_previous_quota: bool,
    ork_bin: &Path,
) -> (Option<&'static str>, bool) {
    let (rel, script) = if machine.is_mac {
        ("Applications/Ork Quota.app", "adapters/macos/install.sh")
    } else {
        (
            ".local/share/plasma/plasmoids/ork.quota",
            "adapters/plasma/install.sh",
        )
    };
    let target_exists = fs::symlink_metadata(machine.home.join(rel)).is_ok();
    let plist_exists = machine.is_mac
        && fs::symlink_metadata(
            machine
                .home
                .join("Library/LaunchAgents/ork.quota-bar.plist"),
        )
        .is_ok();
    if !had_previous_quota && !target_exists && !machine.desktop {
        return (None, false);
    }
    let was_installed = target_exists || plist_exists;
    let target = format!("~/{rel}");
    if machine.is_check {
        log.action("install", &target);
        return (None, false);
    }
    let failed = match machine.run_quiet("sh", &[script, "--ork", &ork_bin.to_string_lossy()]) {
        Ok(()) => {
            log.action("install", &target);
            false
        }
        Err(detail) => {
            let base = format_script_failure(script, &detail);
            log.problem(&format!(
                "{base}; try again with: cargo xtask install --desktop"
            ));
            true
        }
    };
    ((!was_installed).then_some(script), failed)
}

fn format_script_failure(script: &str, detail: &str) -> String {
    if detail.is_empty() {
        format!("{script} failed")
    } else {
        format!("{script}: {detail}")
    }
}

fn is_on_path(bin_dir: &Path, path_var: &OsString) -> bool {
    let canon_bin = fs::canonicalize(bin_dir).ok();
    std::env::split_paths(path_var).any(|entry| {
        entry == bin_dir
            || canon_bin
                .as_ref()
                .is_some_and(|cb| fs::canonicalize(&entry).ok().as_ref() == Some(cb))
    })
}

//! Building `ork`, installing it into `~/.local/bin/ork` and setting up the machine.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process as sys_process;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::console::say;
use crate::context::Context;
use crate::{previous, process};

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

pub(crate) type ExecFn<'a> = &'a dyn Fn(RunMode, &str, &[&str]) -> Result<String, String>;

pub(crate) struct Machine<'a> {
    pub(crate) home: PathBuf,
    pub(crate) path: OsString,
    pub(crate) cargo: String,
    pub(crate) target_dir: PathBuf,
    pub(crate) built_ork: PathBuf,
    pub(crate) is_mac: bool,
    pub(crate) copies: PathBuf,
    pub(crate) is_check: bool,
    pub(crate) desktop: bool,
    pub(crate) exec: ExecFn<'a>,
}

impl Machine<'_> {
    pub(crate) fn call(&self, program: &str, arguments: &[&str]) -> Option<String> {
        (self.exec)(RunMode::Capture, program, arguments).ok()
    }

    pub(crate) fn run_attached(&self, program: &str, arguments: &[&str]) -> bool {
        (self.exec)(RunMode::Attached, program, arguments).is_ok()
    }

    pub(crate) fn run_quiet(&self, program: &str, arguments: &[&str]) -> Result<(), String> {
        (self.exec)(RunMode::Quiet, program, arguments).map(|_| ())
    }
}

#[derive(Default)]
pub(crate) struct Log {
    pub(crate) lines: Vec<String>,
    pub(crate) problems: Vec<String>,
}

impl Log {
    pub(crate) fn action(&mut self, verb: &str, detail: &str) {
        self.lines.push(format!("{verb:<8} {detail}"));
    }

    pub(crate) fn problem(&mut self, message: &str) {
        if !self.problems.iter().any(|existing| existing == message) {
            self.problems.push(message.to_owned());
        }
    }
}

#[derive(Debug)]
pub(crate) struct Report {
    pub(crate) ok: bool,
    pub(crate) lines: Vec<String>,
    pub(crate) problems: Vec<String>,
    pub(crate) copies_tilde: Option<String>,
    pub(crate) rollback_removes: Vec<String>,
    pub(crate) left_for_you: Vec<String>,
    pub(crate) is_check: bool,
}

impl Report {
    fn fatal(message: impl Into<String>, is_check: bool) -> Self {
        Self {
            ok: false,
            lines: Vec::new(),
            problems: vec![message.into()],
            copies_tilde: None,
            rollback_removes: Vec::new(),
            left_for_you: Vec::new(),
            is_check,
        }
    }

    pub(crate) fn render(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.is_check && (self.ok || !self.lines.is_empty()) {
            out.push("Nothing was changed (--check).".to_owned());
        }
        out.extend(self.lines.iter().cloned());
        out.extend(self.problems.iter().map(|p| format!("error: {p}")));
        if let Some(copies) = &self.copies_tilde {
            if !out.is_empty() {
                out.push(String::new());
            }
            out.push(format!("Copies of what was changed: {copies}"));
            out.push("To go back, run this here and then log in again:".to_owned());
            out.push("  ork setup --remove".to_owned());
            out.push(format!("  cp -pPR {copies}/home/. ~/"));
            for script in &self.rollback_removes {
                out.push(format!("  sh {script} --remove"));
            }
        }
        if !self.left_for_you.is_empty() {
            if !out.is_empty() {
                out.push(String::new());
            }
            out.push("Left for you:".to_owned());
            out.extend(self.left_for_you.iter().map(|item| format!("- {item}")));
        }
        out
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
        path: context.path.clone(),
        cargo: cargo.clone(),
        is_mac: cfg!(target_os = "macos"),
        copies,
        is_check: options.is_check,
        desktop: options.desktop,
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
) -> Result<String, String> {
    match mode {
        RunMode::Capture => process::capture(context, program, arguments).ok_or_else(String::new),
        RunMode::Attached => {
            let without = if program == cargo {
                context.cargo_without.as_slice()
            } else {
                &[]
            };
            process::run_without(context, program, arguments, &[], without)
                .then(String::new)
                .ok_or_else(String::new)
        }
        RunMode::Quiet => process::run_quiet(context, program, arguments),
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

    let mut log = Log::default();
    let mut migration = previous::begin(machine);
    if let Err(msg) = place_ork_first(machine, &mut migration, &mut log, existing, |from, to| {
        fs::rename(from, to)
    }) {
        return Report::fatal(msg, machine.is_check);
    }

    migration.take_out_before_setup(&mut log);
    if migration.backup_before_setup(&mut log) {
        if run_setup_step(machine, &mut log, &ork_bin) {
            migration.stop_mail_service(&mut log);
        }
    } else {
        log.problem("~/.local/bin/ork setup: not run, because a file could not be copied");
    }
    let mut rollback_removes = Vec::new();
    if install_herdr_step(machine, &mut log, &mut migration, &ork_bin) {
        rollback_removes.push("adapters/herdr/install.sh".to_owned());
    }
    if let Some(script) =
        install_quota_step(machine, &mut log, migration.had_quota_display(), &ork_bin)
    {
        rollback_removes.push(script.to_owned());
    }

    Report {
        ok: log.problems.is_empty(),
        lines: log.lines,
        problems: log.problems,
        copies_tilde: copies_tilde_path(machine, migration.copied_any()),
        rollback_removes,
        left_for_you: migration.left_for_you(existing == ExistingOrk::Ours),
        is_check: machine.is_check,
    }
}

fn copies_tilde_path(machine: &Machine<'_>, copied_any: bool) -> Option<String> {
    (!machine.is_check && copied_any).then(|| {
        machine.copies.strip_prefix(&machine.home).map_or_else(
            |_| machine.copies.display().to_string(),
            |rel| format!("~/{}", rel.display()),
        )
    })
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
        migration
            .prepare_ork_replacement()
            .inspect_err(|_| cleanup(&staged))?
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
) -> bool {
    if !machine.home.join(".config/herdr-app").is_dir() {
        return false;
    }
    if machine.is_check {
        log.action("install", "~/.config/herdr-app");
        migration.migrate_herdr_desktop(log);
        return false;
    }
    let ork_str = ork_bin.to_string_lossy();
    match machine.run_quiet("sh", &["adapters/herdr/install.sh", "--ork", &ork_str]) {
        Ok(()) => {
            log.action("install", "~/.config/herdr-app");
            migration.migrate_herdr_desktop(log);
        }
        Err(detail) => {
            log.problem(&format_script_failure("adapters/herdr/install.sh", &detail));
        }
    }
    true
}

fn install_quota_step(
    machine: &Machine<'_>,
    log: &mut Log,
    had_previous_quota: bool,
    ork_bin: &Path,
) -> Option<&'static str> {
    let (rel, script) = if machine.is_mac {
        ("Applications/Ork Quota.app", "adapters/macos/install.sh")
    } else {
        (
            ".local/share/plasma/plasmoids/ork.quota",
            "adapters/plasma/install.sh",
        )
    };
    if !had_previous_quota
        && fs::symlink_metadata(machine.home.join(rel)).is_err()
        && !machine.desktop
    {
        return None;
    }
    let target = format!("~/{rel}");
    if machine.is_check {
        log.action("install", &target);
        return None;
    }
    match machine.run_quiet("sh", &[script, "--ork", &ork_bin.to_string_lossy()]) {
        Ok(()) => log.action("install", &target),
        Err(detail) => {
            let base = format_script_failure(script, &detail);
            log.problem(&format!(
                "{base}; try again with: cargo xtask install --desktop"
            ));
        }
    }
    Some(script)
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

fn unique_copies_dir(home: &Path) -> PathBuf {
    let base = home.join(".local/state/ork-install");
    let stamp = utc_timestamp(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    );
    let first = base.join(&stamp);
    if !first.exists() {
        return first;
    }
    (2..1000_u32)
        .map(|suffix| base.join(format!("{stamp}-{suffix}")))
        .find(|candidate| !candidate.exists())
        .unwrap_or(first)
}

pub(crate) fn utc_timestamp(secs: u64) -> String {
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let (hour, min, sec) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    year += u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}-{min:02}-{sec:02}Z")
}

//! Building `ork`, installing it into `~/.local/bin/ork` and setting up the machine.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process as sys_process;

use crate::console::say;
use crate::context::Context;
use crate::install_report::{Log, Report, format_incomplete_note};
use crate::process;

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
        RunMode::Capture | RunMode::Quiet => process::run_checked(context, program, arguments),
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
    }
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
    if is_foreign(machine, &ork_bin) {
        return Report::fatal(
            "~/.local/bin/ork is already installed and belongs to another program",
            machine.is_check,
        );
    }
    let mut log = Log::default();
    if !machine.is_check {
        if !build_ork(machine) {
            return Report::fatal(
                "cargo build --release --locked --package ork failed",
                machine.is_check,
            );
        }
        if let Err(err) = place_ork(&bin_dir, &ork_bin, &machine.built_ork) {
            return Report::fatal(format!("~/.local/bin/ork: {err}"), machine.is_check);
        }
    }
    log.action("install", "~/.local/bin/ork");

    let setup_ok = run_setup_step(machine, &mut log, &ork_bin);
    let herdr_ok = install_herdr_step(machine, &mut log, &ork_bin);
    let quota_ok = install_quota_step(machine, &mut log, &ork_bin);
    let incomplete_note = (!setup_ok).then(|| {
        let mut items = vec!["setting up the harnesses (ork setup)"];
        if !herdr_ok {
            items.push("installing the Herdr integration");
        }
        if !quota_ok {
            items.push("installing the quota display");
        }
        format_incomplete_note(&items, machine.desktop)
    });
    Report {
        ok: log.problems.is_empty(),
        lines: log.lines,
        problems: log.problems,
        incomplete_note,
        is_check: machine.is_check,
    }
}

/// True when something is at `~/.local/bin/ork` that is not this program.
fn is_foreign(machine: &Machine<'_>, ork_bin: &Path) -> bool {
    fs::symlink_metadata(ork_bin).is_ok()
        && !machine
            .call(&ork_bin.to_string_lossy(), &["--version"])
            .is_some_and(|version| version.starts_with("ork "))
}

fn build_ork(machine: &Machine<'_>) -> bool {
    let target = machine.target_dir.to_string_lossy();
    let args = [
        "build", "--release", "--locked", "--package", "ork", "--target-dir", &target,
    ];
    machine.run_attached(&machine.cargo, &args) && machine.built_ork.is_file()
}

/// Puts the new binary in place in one step, so that a session never finds half of it.
fn place_ork(bin_dir: &Path, ork_bin: &Path, built_ork: &Path) -> io::Result<()> {
    let (staged, created_dir) = stage_new_binary(bin_dir, built_ork)?;
    fs::rename(&staged, ork_bin).inspect_err(|_| {
        let _ = fs::remove_file(&staged);
        if created_dir {
            let _ = fs::remove_dir(bin_dir);
        }
    })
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

/// Updates the Herdr plugin where Herdr Desktop is used. False when that failed.
fn install_herdr_step(machine: &Machine<'_>, log: &mut Log, ork_bin: &Path) -> bool {
    if !machine.home.join(".config/herdr-app").is_dir() {
        return true;
    }
    if !machine.is_check {
        let ork = ork_bin.to_string_lossy();
        let script = "adapters/herdr/install.sh";
        if let Err(detail) = machine.run_quiet("sh", &[script, "--ork", &ork]) {
            log.problem(&format_script_failure(script, &detail));
            return false;
        }
    }
    log.action("install", "~/.config/herdr-app");
    true
}

/// Installs the quota display if it is asked for or was there before. False when that failed.
fn install_quota_step(machine: &Machine<'_>, log: &mut Log, ork_bin: &Path) -> bool {
    let (display, script) = if machine.is_mac {
        ("Applications/Ork Quota.app", "adapters/macos/install.sh")
    } else {
        (
            ".local/share/plasma/plasmoids/ork.quota",
            "adapters/plasma/install.sh",
        )
    };
    if !machine.desktop && fs::symlink_metadata(machine.home.join(display)).is_err() {
        return true;
    }
    if !machine.is_check
        && let Err(detail) = machine.run_quiet("sh", &[script, "--ork", &ork_bin.to_string_lossy()])
    {
        let failure = format_script_failure(script, &detail);
        log.problem(&format!(
            "{failure}; try again with: cargo xtask install --desktop"
        ));
        return false;
    }
    log.action("install", &format!("~/{display}"));
    true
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

#[cfg(test)]
mod tests;

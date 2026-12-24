//! Running other programs from the repository root.

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::process::{Command, Stdio};

use crate::context::Context;

/// Runs a program with the terminal attached. True when it exits successfully.
pub(crate) fn run(
    context: &Context,
    program: impl AsRef<OsStr>,
    arguments: &[&str],
    variables: &[(&str, &str)],
) -> bool {
    run_without(context, program, arguments, variables, &[])
}

/// The same, with named variables removed from the child's environment.
pub(crate) fn run_without(
    context: &Context,
    program: impl AsRef<OsStr>,
    arguments: &[&str],
    variables: &[(&str, &str)],
    without: &[OsString],
) -> bool {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .envs(variables.iter().copied())
        .current_dir(&context.root);
    for variable in without {
        command.env_remove(variable);
    }
    command.status().is_ok_and(|status| status.success())
}

/// Runs a program and returns what it printed, or nothing when it fails.
pub(crate) fn capture(
    context: &Context,
    program: impl AsRef<OsStr>,
    arguments: &[&str],
) -> Option<String> {
    let output = Command::new(program)
        .args(arguments)
        .current_dir(&context.root)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if output.status.success() {
        String::from_utf8(output.stdout).ok()
    } else {
        None
    }
}

/// Runs a program with standard input closed. Returns what it printed, on failure as the error.
pub(crate) fn run_checked(
    context: &Context,
    program: &str,
    arguments: &[&str],
) -> Result<String, String> {
    let out = Command::new(program)
        .args(arguments)
        .current_dir(&context.root)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| err.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if out.status.success() {
        return Ok(stdout.into_owned());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    Err(format!("{}{}", stderr.trim(), stdout.trim()))
}

/// Runs a program with the given bytes on its standard input. Nothing when it cannot be started.
pub(crate) fn feed(
    context: &Context,
    program: impl AsRef<OsStr>,
    arguments: &[&str],
    input: &[u8],
) -> Option<bool> {
    let mut child = Command::new(program)
        .args(arguments)
        .current_dir(&context.root)
        .stdin(Stdio::piped())
        .spawn()
        .ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        // A program that exits without reading its input has not failed.
        let _ = stdin.write_all(input);
    }
    Some(child.wait().is_ok_and(|status| status.success()))
}

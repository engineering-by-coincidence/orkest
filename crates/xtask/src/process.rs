//! Running other programs from the repository root.

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::process::{Command, Stdio};

use crate::context::Context;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CmdError {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

impl CmdError {
    pub(crate) fn failed(message: impl Into<String>) -> Self {
        Self {
            code: None,
            stdout: String::new(),
            stderr: message.into(),
        }
    }

    #[cfg(test)]
    pub(crate) fn exited(code: i32, stdout: impl Into<String>, stderr: impl Into<String>) -> Self {
        Self {
            code: Some(code),
            stdout: stdout.into(),
            stderr: stderr.into(),
        }
    }

    pub(crate) fn detail(&self) -> String {
        format!("{}{}", self.stderr.trim(), self.stdout.trim())
    }
}

impl From<&str> for CmdError {
    fn from(message: &str) -> Self {
        Self::failed(message)
    }
}

impl From<String> for CmdError {
    fn from(message: String) -> Self {
        Self::failed(message)
    }
}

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

/// Runs a program with standard input closed, preserving exit code, stdout and stderr on failure.
pub(crate) fn run_checked(
    context: &Context,
    program: &str,
    arguments: &[&str],
) -> Result<String, CmdError> {
    let out = Command::new(program)
        .args(arguments)
        .current_dir(&context.root)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| CmdError::failed(err.to_string()))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        return Ok(stdout);
    }
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    Err(CmdError {
        code: out.status.code(),
        stdout,
        stderr,
    })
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

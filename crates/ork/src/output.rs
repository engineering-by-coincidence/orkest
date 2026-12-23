//! The only module that writes to the terminal.

use std::fmt::Display;
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::MetadataExt;

use ork_gate::Streams;
use serde::Serialize;

use crate::error::Error;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Format {
    Text,
    Json,
}

impl Format {
    pub(crate) fn from_json_flag(json: bool) -> Self {
        if json { Self::Json } else { Self::Text }
    }
}

/// Writes one report to standard output in the requested format.
#[expect(
    clippy::disallowed_methods,
    reason = "this module is where reports reach the terminal"
)]
pub(crate) fn emit<Report: Serialize + Display>(
    report: &Report,
    format: Format,
) -> Result<(), Error> {
    match format {
        Format::Text => writeln!(io::stdout().lock(), "{report}")?,
        Format::Json => json(report)?,
    }
    Ok(())
}

/// Writes one value to standard output as JSON.
#[expect(
    clippy::disallowed_methods,
    reason = "this module is where reports reach the terminal"
)]
pub(crate) fn json(value: &impl Serialize) -> Result<(), Error> {
    let mut stdout = io::stdout().lock();
    serde_json::to_writer_pretty(&mut stdout, value)?;
    writeln!(stdout)?;
    Ok(())
}

/// Writes one value to standard output as JSON on a line of its own, for a program that waits for it.
#[expect(
    clippy::disallowed_methods,
    reason = "this module is where answers reach the program that asked"
)]
pub(crate) fn line(value: &impl Serialize) -> Result<(), Error> {
    let line = serde_json::to_string(value)?;
    writeln!(io::stdout().lock(), "{line}")?;
    Ok(())
}

/// The terminal, for the output of a command that ork runs.
#[expect(
    clippy::disallowed_methods,
    reason = "this module is where a command's output reaches the terminal"
)]
pub(crate) fn streams() -> Streams {
    let (stdout, stderr) = (io::stdout(), io::stderr());
    let is_one = place(&stdout).is_some_and(|it| place(&stderr) == Some(it));
    Streams {
        stdout: Box::new(stdout),
        stderr: if is_one { None } else { Some(Box::new(stderr)) },
    }
}

/// The device and the number of the file, pipe or terminal that a stream leads to.
fn place(stream: &impl AsFd) -> Option<(u64, u64)> {
    let file = File::from(stream.as_fd().try_clone_to_owned().ok()?);
    let file = file.metadata().ok()?;
    Some((file.dev(), file.ino()))
}

/// Passes on a part of a text to standard output, for someone who follows it.
#[expect(
    clippy::disallowed_methods,
    reason = "this module is where texts reach the terminal"
)]
pub(crate) fn passage(text: &[u8]) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(text)?;
    stdout.flush()
}

/// Writes one line about progress to standard error, apart from the output it is about.
#[expect(
    clippy::disallowed_methods,
    reason = "this module is where notes reach the terminal"
)]
pub(crate) fn note(text: &str) {
    let _ = writeln!(io::stderr().lock(), "{text}");
}

/// Writes a failure to standard error. If that fails too there is nowhere left to report it.
#[expect(
    clippy::disallowed_methods,
    reason = "this module is where failures reach the terminal"
)]
pub(crate) fn failure(error: &Error) {
    let _ = writeln!(io::stderr().lock(), "error: {error}");
}

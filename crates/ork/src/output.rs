//! The only module that writes to the terminal.

use std::fmt::Display;
use std::io::{self, Write};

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
    let mut stdout = io::stdout().lock();
    match format {
        Format::Text => writeln!(stdout, "{report}")?,
        Format::Json => {
            serde_json::to_writer_pretty(&mut stdout, report)?;
            writeln!(stdout)?;
        }
    }
    Ok(())
}

/// Writes a failure to standard error. If that fails too there is nowhere left to report it.
#[expect(
    clippy::disallowed_methods,
    reason = "this module is where failures reach the terminal"
)]
pub(crate) fn failure(error: &Error) {
    let _ = writeln!(io::stderr().lock(), "error: {error}");
}

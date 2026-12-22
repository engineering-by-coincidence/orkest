//! The only module in xtask that writes to the terminal.

use std::io::{self, Write};

/// Writes one line to standard error, so it never mixes into output a caller captures.
#[expect(
    clippy::disallowed_methods,
    reason = "this module is where xtask reaches the terminal"
)]
pub(crate) fn say(line: &str) {
    let _ = writeln!(io::stderr().lock(), "{line}");
}

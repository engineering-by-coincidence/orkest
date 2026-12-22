//! Everything the process environment contributes, captured once.

use std::ffi::OsString;
use std::path::PathBuf;

/// Set for a command that runs inside the gate, and for everything it starts.
pub(crate) const GATE_HELD: &str = "ORK_GATE_HELD";

pub(crate) struct Environment {
    pub(crate) ork_home: Option<OsString>,
    /// From HOME alone. The standard library would fall back to the account database, so a
    /// process with a scrubbed environment would reach the real home without being told to.
    pub(crate) user_home: Option<PathBuf>,
    pub(crate) directory: Option<PathBuf>,
    pub(crate) gate_held: bool,
}

impl Environment {
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the one place the binary reads the process environment"
    )]
    pub(crate) fn capture() -> Self {
        Self {
            ork_home: std::env::var_os(ork_home::VARIABLE),
            user_home: std::env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from),
            directory: std::env::current_dir().ok(),
            gate_held: std::env::var_os(GATE_HELD).is_some(),
        }
    }
}

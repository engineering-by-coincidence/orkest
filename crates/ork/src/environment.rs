//! Everything the process environment contributes, captured once.

use std::ffi::OsString;
use std::path::PathBuf;

pub(crate) struct Environment {
    pub(crate) ork_home: Option<OsString>,
    pub(crate) user_home: Option<PathBuf>,
}

impl Environment {
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the one place the binary reads the process environment"
    )]
    pub(crate) fn capture() -> Self {
        Self {
            ork_home: std::env::var_os(ork_home::VARIABLE),
            user_home: std::env::home_dir(),
        }
    }
}

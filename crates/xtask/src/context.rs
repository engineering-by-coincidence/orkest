//! What xtask learns from its surroundings, captured once.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub(crate) struct Context {
    /// The repository root.
    pub(crate) root: PathBuf,
    /// The cargo that started this task.
    pub(crate) cargo: OsString,
    /// True on a continuous integration runner.
    pub(crate) ci: bool,
    /// The user's home directory, for paths in git configuration that start with a tilde.
    pub(crate) user_home: Option<PathBuf>,
}

impl Context {
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the one place xtask reads the process environment"
    )]
    pub(crate) fn capture() -> Self {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        Self {
            root: manifest
                .ancestors()
                .nth(2)
                .unwrap_or(manifest)
                .to_path_buf(),
            cargo: std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo")),
            ci: std::env::var_os("CI").is_some_and(|value| value == "true"),
            user_home: std::env::home_dir(),
        }
    }
}

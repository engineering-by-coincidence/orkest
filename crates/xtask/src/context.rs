//! What xtask learns from its surroundings, captured once.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub(crate) struct Context {
    /// The repository root.
    pub(crate) root: PathBuf,
    /// The cargo that started this task.
    pub(crate) cargo: OsString,
    /// True on a continuous integration runner.
    pub(crate) ci: bool,
    /// The user's home directory, for paths in git configuration that start with a tilde.
    pub(crate) user_home: Option<PathBuf>,
    /// The `PATH` variable, for checking whether `~/.local/bin` is reachable.
    pub(crate) path: OsString,
    /// Inherited `GIT_*` variable names, captured so git hooks can scrub them when starting cargo.
    pub(crate) git_variables: Vec<OsString>,
    /// Variable names removed when starting cargo.
    pub(crate) cargo_without: Vec<OsString>,
}

impl Context {
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the one place xtask reads the process environment"
    )]
    pub(crate) fn capture() -> Self {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let git_variables = std::env::vars_os()
            .map(|(name, _)| name)
            .filter(|name| is_git_variable(name))
            .collect();
        let root = manifest
            .ancestors()
            .nth(2)
            .unwrap_or(manifest)
            .to_path_buf();
        Self {
            root,
            cargo: std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo")),
            ci: std::env::var_os("CI").is_some_and(|value| value == "true"),
            user_home: std::env::home_dir(),
            path: std::env::var_os("PATH").unwrap_or_default(),
            git_variables,
            cargo_without: Vec::new(),
        }
    }

    /// A copy whose `cargo` invocations do not inherit any `GIT_*` variable.
    pub(crate) fn without_git_for_cargo(&self) -> Self {
        Self {
            cargo_without: self.git_variables.clone(),
            ..self.clone()
        }
    }
}

pub(crate) fn is_git_variable(name: &OsStr) -> bool {
    name.as_encoded_bytes().starts_with(b"GIT_")
}

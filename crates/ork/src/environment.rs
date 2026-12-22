//! Everything the process environment contributes, captured once.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// Set for a command that runs inside the gate, and for everything it starts.
pub(crate) const GATE_HELD: &str = "ORK_GATE_HELD";

pub(crate) struct Environment {
    pub(crate) ork_home: Option<OsString>,
    /// From HOME alone. The standard library would fall back to the account database, so a
    /// process with a scrubbed environment would reach the real home without being told to.
    pub(crate) user_home: Option<PathBuf>,
    pub(crate) claude_home: Option<PathBuf>,
    pub(crate) codex_home: Option<PathBuf>,
    path: OsString,
    /// This binary.
    executable: Option<PathBuf>,
    pub(crate) directory: Option<PathBuf>,
    pub(crate) gate_held: bool,
    /// The name this binary was started by, for messages that tell someone to run it.
    pub(crate) program: String,
    /// True when the arguments ask for the hook, even if the rest of them make no sense.
    pub(crate) is_hook: bool,
}

impl Environment {
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the one place the binary reads the process environment"
    )]
    pub(crate) fn capture() -> Self {
        let directory = |variable| {
            let value = std::env::var_os(variable).filter(|value| !value.is_empty());
            value.map(PathBuf::from)
        };
        let mut arguments = std::env::args_os();
        let program = arguments.next().unwrap_or_default();
        Self {
            program: Path::new(&program)
                .file_name()
                .map_or_else(|| "ork".into(), |name| name.to_string_lossy().into_owned()),
            is_hook: arguments.any(|argument| argument == "hook"),
            ork_home: std::env::var_os(ork_home::VARIABLE),
            user_home: directory("HOME"),
            claude_home: directory("CLAUDE_CONFIG_DIR"),
            codex_home: directory("CODEX_HOME"),
            path: std::env::var_os("PATH").unwrap_or_default(),
            executable: std::env::current_exe().ok(),
            directory: std::env::current_dir().ok(),
            gate_held: std::env::var_os(GATE_HELD).is_some(),
        }
    }

    /// The program that a shell would start for a name.
    pub(crate) fn find(&self, name: &str) -> Option<PathBuf> {
        let is_program = |path: &PathBuf| {
            let file = fs::metadata(path);
            file.is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
        };
        std::env::split_paths(&self.path)
            .filter(|directory| directory.is_absolute())
            .map(|directory| directory.join(name))
            .find(is_program)
    }

    /// Where a shell finds this binary under the name it was started by. The path is not
    /// resolved, so it stays the same when the binary is replaced by a newer one.
    pub(crate) fn installed_as(&self) -> Option<PathBuf> {
        let found = self.find(&self.program)?;
        let is_this =
            fs::canonicalize(&found).ok()? == fs::canonicalize(self.executable.as_ref()?).ok()?;
        is_this.then_some(found)
    }
}

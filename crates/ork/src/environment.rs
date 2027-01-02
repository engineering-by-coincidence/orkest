//! Everything the process environment contributes, captured once.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::parent_id;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ork_delegation::VARIABLE as RUN;
use ork_harness::{Harness, Launcher, Places, Route, Worker, is_of_a_session};
use ork_home::{Home, HomeError};
use rustix::process::{Pid, getsid};
use rustix::system::uname;

/// Set for a command that runs inside the gate, and for everything it starts: the process that holds
/// the gate for it.
pub(crate) const GATE_HELD: &str = "ORK_GATE_HELD";

pub(crate) struct Environment {
    ork_home: Option<OsString>,
    /// From HOME alone. The standard library would fall back to the account database, so a
    /// process with a scrubbed environment would reach the real home without being told to.
    pub(crate) user_home: Option<PathBuf>,
    claude_home: Option<PathBuf>,
    codex_home: Option<PathBuf>,
    xdg_config_home: Option<PathBuf>,
    opencode_config_dir: Option<PathBuf>,
    opencode_home: Option<PathBuf>,
    /// A session variable identifying an `OpenCode` caller, even without the plugin.
    opencode_variable: Option<&'static str>,
    kiro_home: Option<PathBuf>,
    /// Where Kiro has a marker for each running turn. Its hooks are told.
    pub(crate) kiro_turns: Option<PathBuf>,
    openrouter_key: Option<String>,
    pub(crate) jev_bus: Option<(&'static str, OsString)>,
    pub(crate) path: OsString,
    pub(crate) temporary: PathBuf,
    /// This binary.
    pub(crate) executable: Option<PathBuf>,
    pub(crate) directory: Option<PathBuf>,
    pub(crate) herdr: Option<ork_herdr::Context>,
    pub(crate) gate_held: Option<u32>,
    pub(crate) shared_resource: Option<&'static str>,
    /// True for an agent that ork has started, and for its hooks.
    pub(crate) is_worker: bool,
    /// The run of that agent. One that ork only asks for its quota has none.
    pub(crate) run: Option<u32>,
    pub(crate) pages: Pages,
    /// The name this binary was started by, for messages that tell someone to run it.
    pub(crate) program: String,
    /// The name of this machine, without its domain and in lower case.
    pub(crate) machine: String,
    /// True when the arguments ask for the hook, even if the rest of them make no sense.
    pub(crate) is_hook: bool,
    /// True when `ork hook kiro` was invoked, which must always exit 0.
    pub(crate) is_kiro_hook: bool,
    /// The sessions whose agents or hooks may have started this. A harness that was started from
    /// another one passes on what that one had set.
    pub(crate) callers: Vec<Caller>,
    /// The names of all variables that belong to such a session.
    session_variables: Vec<OsString>,
    /// The variables among those that name an account which are set.
    account_variables: Vec<&'static str>,
    /// The process that started this one. For a hook, that is the harness.
    pub(crate) parent: u32,
}

/// A session that may have started this process.
pub(crate) struct Caller {
    pub(crate) harness: Harness,
    pub(crate) id: String,
    /// What leads to it from outside.
    pub(crate) route: Route,
}

/// What a terminal can show, if there is one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Pages {
    /// One line after the other. What only passes output on says that it is dumb, or nothing.
    None,
    /// The user wants no colours.
    Plain,
    Coloured,
}

/// The time since 1970.
pub(crate) fn now() -> Duration {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default()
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
        let text = |variable| std::env::var(variable).ok().filter(|it| !it.is_empty());
        let caller = |harness: Harness| {
            let route = harness.route_variables().iter();
            Some(Caller {
                harness,
                id: text(harness.session_variable())?,
                route: route
                    .filter_map(|name| Some(((*name).to_owned(), text(name)?)))
                    .collect(),
            })
        };
        let mut arguments = std::env::args_os();
        let program = arguments.next().unwrap_or_default();
        let args: Vec<_> = arguments.collect();
        let is_hook = args.iter().any(|argument| argument == "hook");
        let is_kiro_hook = is_hook && args.iter().any(|argument| argument == "kiro");
        let parent = parent_id();
        let herdr = herdr_context(text, directory, parent);
        Self {
            program: Path::new(&program)
                .file_name()
                .map_or_else(|| "ork".into(), |name| name.to_string_lossy().into_owned()),
            machine: machine(),
            is_hook,
            is_kiro_hook,
            callers: Harness::ALL.into_iter().filter_map(caller).collect(),
            session_variables: std::env::vars_os()
                .map(|(name, _)| name)
                .filter(|name| name.to_str().is_some_and(is_of_a_session))
                .collect(),
            account_variables: Worker::ALL
                .iter()
                .flat_map(|worker| worker.account_variables())
                .copied()
                .filter(|variable| text(variable).is_some())
                .collect(),
            ork_home: std::env::var_os(ork_home::VARIABLE),
            user_home: directory("HOME").filter(|home| home.is_absolute()),
            claude_home: directory("CLAUDE_CONFIG_DIR"),
            codex_home: directory("CODEX_HOME"),
            xdg_config_home: directory("XDG_CONFIG_HOME").filter(|path| path.is_absolute()),
            opencode_config_dir: directory("OPENCODE_CONFIG_DIR"),
            opencode_variable: opencode_variable(text),
            opencode_home: directory("XDG_DATA_HOME")
                .filter(|path| path.is_absolute())
                .map(|base| base.join("opencode")),
            kiro_home: directory("KIRO_HOME"),
            kiro_turns: directory("KIRO_TURN_MARKER_DIR"),
            jev_bus: jev_bus(text, directory),
            openrouter_key: text("OPENROUTER_API_KEY"),
            path: std::env::var_os("PATH").unwrap_or_default(),
            temporary: std::env::temp_dir(),
            executable: std::env::current_exe().ok(),
            directory: std::env::current_dir().ok(),
            herdr,
            shared_resource: [
                "CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR", "VIRTUAL_ENV", "DATABASE_URL",
                "PYTEST_ADDOPTS",
            ]
            .into_iter()
            .find(|name| std::env::var_os(name).is_some()),
            gate_held: text(GATE_HELD).and_then(|process| process.parse().ok()),
            is_worker: std::env::var_os(RUN).is_some(),
            run: text(RUN).and_then(|run| run.parse().ok()),
            pages: pages(text),
            parent,
        }
    }

    pub(crate) fn home(&self) -> Result<Home, HomeError> {
        Home::resolve(self.ork_home.as_deref(), self.user_home.as_deref())
    }

    /// Check at use time. An MCP server may have started before the marker appeared.
    pub(crate) fn opencode_disabled(&self) -> bool {
        self.home()
            .is_ok_and(|home| home.root().join("disable-opencode").is_file())
    }

    pub(crate) fn called_by_opencode(&self) -> bool {
        self.opencode_variable.is_some() || opencode_ancestor(self.parent)
    }

    /// Where the harnesses may be.
    pub(crate) fn places(&self) -> Places<'_> {
        Places {
            user_home: self.user_home.as_deref(),
            claude_home: self.claude_home.as_deref(),
            codex_home: self.codex_home.as_deref(),
            xdg_config: self.xdg_config_home.as_deref(),
            opencode_config: self.opencode_config_dir.as_deref(),
            kiro_home: self.kiro_home.as_deref(),
        }
    }

    /// The session id set in the environment for `harness`, when present.
    pub(crate) fn caller_id(&self, harness: Harness) -> Option<&str> {
        self.callers
            .iter()
            .find(|caller| caller.harness == harness)
            .map(|caller| caller.id.as_str())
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

    /// What it takes to start a worker, if it is installed.
    pub(crate) fn launcher(&self, worker: Worker) -> Option<Launcher> {
        if worker == Worker::OpenCode && self.opencode_disabled() {
            return None;
        }
        Some(Launcher {
            worker,
            program: self.find(worker.program())?,
            without: self.session_variables.clone(),
            home: self.home_for(worker).map(Path::to_path_buf),
        })
    }

    /// Whose account a worker uses: the variable that it prefers, or the home with its login.
    pub(crate) fn account(&self, launcher: &Launcher) -> String {
        self.account_of(launcher.worker, launcher.home.as_deref())
    }

    /// Whose account an interactive session of `harness` uses.
    pub(crate) fn harness_account(&self, harness: Harness) -> String {
        self.worker_account(harness.worker())
    }

    /// Whose account `worker` uses in this environment.
    pub(crate) fn worker_account(&self, worker: Worker) -> String {
        self.account_of(worker, self.home_for(worker))
    }

    /// The variable here that would lead `worker` to another login than the one in its home.
    pub(crate) fn key_variable(&self, worker: Worker) -> Option<&'static str> {
        let is_set = |it: &&'static str| {
            self.account_variables.contains(it)
                || (worker == Worker::OpenCode && self.openrouter_key.is_some())
        };
        worker.key_variables().iter().copied().find(is_set)
    }

    fn home_for(&self, worker: Worker) -> Option<&Path> {
        match worker {
            Worker::ClaudeCode => self.claude_home.as_deref(),
            Worker::Codex => self.codex_home.as_deref(),
            Worker::OpenCode => self.opencode_home.as_deref(),
            Worker::Antigravity | Worker::Kiro => None,
        }
    }

    fn account_of(&self, worker: Worker, home: Option<&Path>) -> String {
        let mut preferred = worker.account_variables().iter();
        if let Some(variable) = preferred.find(|it| self.account_variables.contains(it)) {
            return (*variable).to_owned();
        }
        home.map_or_else(
            || self.usual_account(worker),
            |home| home.display().to_string(),
        )
    }

    /// The usual home that names a worker's account when no variable overrides it.
    pub(crate) fn usual_account(&self, worker: Worker) -> String {
        let user_home = self.user_home.as_deref().unwrap_or(Path::new("~"));
        user_home.join(worker.usual_home()).display().to_string()
    }

    /// The variables that belong to a calling session and must not leak into a probe.
    pub(crate) fn session_variables(&self) -> &[OsString] {
        &self.session_variables
    }

    /// The key from `OPENROUTER_API_KEY` or `auth.json` in the `opencode` data directory.
    pub(crate) fn openrouter_key(&self) -> Option<String> {
        if self.opencode_disabled() {
            return None;
        }
        let usual = || {
            self.user_home
                .as_ref()
                .map(|h| h.join(Worker::OpenCode.usual_home()))
        };
        let data = self.opencode_home.clone().or_else(usual);
        ork_harness::usage::openrouter_key(self.openrouter_key.as_deref(), data.as_deref())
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

fn pages(text: impl Fn(&'static str) -> Option<String>) -> Pages {
    match (text("TERM").as_deref(), text("NO_COLOR")) {
        (None | Some("dumb"), _) => Pages::None,
        (_, Some(_)) => Pages::Plain,
        (_, None) => Pages::Coloured,
    }
}

fn opencode_variable(text: impl Fn(&'static str) -> Option<String>) -> Option<&'static str> {
    [
        "OPENCODE_SESSION_ID", "ORK_OPENCODE_SOCKET", "OPENCODE", "OPENCODE_TERMINAL", "AI_AGENT",
    ]
    .into_iter()
    .find(|name| match *name {
        "AI_AGENT" => text(name).as_deref() == Some("opencode"),
        "OPENCODE" | "OPENCODE_TERMINAL" => text(name).as_deref() == Some("1"),
        _ => text(name).is_some(),
    })
}

/// A shell can drop all identifying variables. On Linux, check its ancestors too.
fn opencode_ancestor(mut pid: u32) -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    for _ in 0..32 {
        let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
            break;
        };
        // The command name may itself contain spaces and parentheses.
        let Some((_, rest)) = stat.split_once('(') else {
            break;
        };
        let Some((name, fields)) = rest.rsplit_once(") ") else {
            break;
        };
        if matches!(name, "opencode" | "opencode-pty") {
            return true;
        }
        let Some(parent) = fields
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
        else {
            break;
        };
        if parent == 0 || parent == pid {
            break;
        }
        pid = parent;
    }
    false
}

fn machine() -> String {
    let name = uname().nodename().to_string_lossy().to_lowercase();
    name.split('.').next().unwrap_or_default().to_owned()
}

fn session_leader(parent: u32) -> Option<u32> {
    let pid = i32::try_from(parent).ok().and_then(Pid::from_raw);
    let leader = getsid(pid).or_else(|_| getsid(None)).ok()?;
    u32::try_from(leader.as_raw_nonzero().get()).ok()
}

fn herdr_context(
    text: impl Fn(&'static str) -> Option<String>,
    directory: impl Fn(&'static str) -> Option<PathBuf>,
    parent: u32,
) -> Option<ork_herdr::Context> {
    Some(ork_herdr::Context {
        terminal: text(ork_herdr::TERMINAL_VARIABLE)?,
        socket: directory(ork_herdr::SOCKET_VARIABLE)?,
        process_session: session_leader(parent),
    })
}

fn jev_bus(
    text: impl Fn(&'static str) -> Option<String>,
    directory: impl Fn(&'static str) -> Option<PathBuf>,
) -> Option<(&'static str, OsString)> {
    if text("ORK_JEV").as_deref() != Some("marked") {
        return None;
    }
    if let Some(address) = text("DBUS_SESSION_BUS_ADDRESS") {
        return (address.starts_with("unix:") && !address.contains(';'))
            .then(|| ("DBUS_SESSION_BUS_ADDRESS", address.into()));
    }
    let runtime = directory("XDG_RUNTIME_DIR")?;
    (runtime.is_absolute() && runtime.join("bus").symlink_metadata().is_ok())
        .then(|| ("XDG_RUNTIME_DIR", runtime.into_os_string()))
}

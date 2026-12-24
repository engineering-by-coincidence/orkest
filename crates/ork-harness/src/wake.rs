//! Waking an idle session. Every harness here takes a text from another process into the queue of
//! an open session, which starts a turn with it.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::net::SocketAddr;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};
use std::{error, fmt};

use ork_home::{connect_until, remaining};
use serde_json::json;

use crate::Harness;
use crate::process::{CallError, run_with};

/// How long a session may take to accept a text on its socket.
const PATIENCE: Duration = Duration::from_secs(3);

/// Where Claude Code and `OpenCode` take texts for a session.
const SOCKET: &str = "CLAUDE_CODE_MESSAGING_SOCKET";
const OPENCODE_SOCKET: &str = "ORK_OPENCODE_SOCKET";

/// What leads `agy` to the local server of an open Antigravity session.
const SERVER: &str = "ANTIGRAVITY_LS_ADDRESS";
const TOKEN: &str = "ANTIGRAVITY_CSRF_TOKEN";

/// What leads to a session from outside: variables that its own processes have. Whoever has them
/// can control the session.
pub type Route = BTreeMap<String, String>;

/// A text that wakes a session.
pub struct Notice<'a> {
    /// The id of the session.
    pub to: &'a str,
    /// The home of its harness, if that is not the usual one.
    pub home: Option<&'a Path>,
    pub route: &'a Route,
    /// The CLI of its harness on the caller's `PATH`, when one takes texts for its sessions.
    pub program: Option<&'a Path>,
    /// True when the recipient holds a running `ork mail wait` lock.
    pub is_waiting: bool,
    /// The name this binary runs under, for reasons shown to the sender.
    pub ork: &'a str,
    /// The name of the sender.
    pub from: &'a str,
    pub text: &'a str,
}

/// Why a session was not woken.
#[derive(Debug)]
pub enum WakeError {
    /// A newer version of ork may know it.
    NoHarness,
    /// Nobody has said how to reach it.
    NoRoute(Harness),
    /// It has no background `mail wait` job running to wake it.
    NoWaiter(String),
    /// Its saved address does not point to this machine.
    NotLocal,
    /// Its CLI is not on the caller's `PATH`.
    NoProgram(&'static str),
    Call(CallError),
}

impl WakeError {
    /// True when another program could not wake the session either. A command of an agent can run in a
    /// sandbox, where it reaches nobody.
    pub fn is_final(&self) -> bool {
        matches!(
            self,
            Self::NoHarness | Self::NoRoute(_) | Self::NoWaiter(_) | Self::NotLocal
        )
    }
}

impl From<CallError> for WakeError {
    fn from(error: CallError) -> Self {
        Self::Call(error)
    }
}

impl Harness {
    /// The variables that make up the route to a session.
    pub fn route_variables(self) -> &'static [&'static str] {
        match self {
            Self::ClaudeCode => &[SOCKET],
            Self::Codex | Self::Kiro => &[],
            Self::Antigravity => &[SERVER, TOKEN],
            Self::OpenCode => &[OPENCODE_SOCKET],
        }
    }

    /// Hands a text to an idle session. That it was accepted does not mean that the session has
    /// read it: Antigravity accepts one for a session that does not exist, too.
    pub fn wake(self, notice: &Notice<'_>, deadline: Option<Instant>) -> Result<(), WakeError> {
        let cap = Instant::now() + PATIENCE;
        let deadline = deadline.map_or(cap, |it| it.min(cap));
        let no_route = || WakeError::NoRoute(self);
        let mut command = match self {
            Self::ClaudeCode | Self::OpenCode => {
                let key = if self == Self::ClaudeCode {
                    SOCKET
                } else {
                    OPENCODE_SOCKET
                };
                let socket = notice.route.get(key).ok_or_else(no_route)?;
                return post(Path::new(socket), notice, deadline).map_err(socket_error);
            }
            Self::Codex => {
                let program = notice.program.ok_or(WakeError::NoProgram("codex"))?;
                let mut codex = Command::new(program);
                codex.args(["queue", "--thread", notice.to, "--message", notice.text]);
                match notice.home {
                    Some(home) => codex.env("CODEX_HOME", home),
                    // The one here belongs to the sender.
                    None => codex.env_remove("CODEX_HOME"),
                };
                codex
            }
            Self::Antigravity => {
                let get = |key| {
                    notice
                        .route
                        .get(key)
                        .filter(|v| !v.is_empty())
                        .ok_or_else(no_route)
                };
                let (server, token) = (get(SERVER)?, get(TOKEN)?);
                if !is_loopback(server) {
                    return Err(WakeError::NotLocal);
                }
                let mut agy = Command::new(notice.program.ok_or(WakeError::NoProgram("agy"))?);
                agy.args(["agentapi", "send-message", notice.to, notice.text])
                    .env_remove("ANTIGRAVITY_AGENTAPI_EXE")
                    .env(SERVER, server)
                    .env(TOKEN, token);
                agy
            }
            Self::Kiro => {
                return if notice.is_waiting {
                    Ok(())
                } else {
                    Err(WakeError::NoWaiter(notice.ork.to_owned()))
                };
            }
        };
        let patience = remaining(deadline).map_err(|_| CallError::Slow)?;
        run_with(&mut command, "", patience)
            .map(|_| ())
            .map_err(Into::into)
    }
}

fn socket_error(error: io::Error) -> WakeError {
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => CallError::Slow.into(),
        _ => CallError::Broken(error).into(),
    }
}

/// True when `address` names a TCP port on this machine (`localhost`, `127.0.0.0/8` or `[::1]`).
fn is_loopback(address: &str) -> bool {
    let schemes = ["http://", "https://"];
    let found = schemes.iter().find_map(|it| address.strip_prefix(it));
    let address = found
        .unwrap_or(address)
        .replacen("localhost:", "127.0.0.1:", 1);
    let address = address.parse::<SocketAddr>();
    address.is_ok_and(|it| it.ip().is_loopback() && it.port() > 0)
}

/// Writes a line to the socket of a Claude Code session, which does not answer.
fn post(socket: &Path, notice: &Notice<'_>, deadline: Instant) -> io::Result<()> {
    let line = json!({
        "type": "user",
        "from": notice.from,
        "message": { "role": "user", "content": notice.text },
    });
    let mut stream = connect_until(socket, deadline)?;
    stream.set_write_timeout(Some(remaining(deadline)?))?;
    stream.write_all(format!("{line}\n").as_bytes())
}

impl fmt::Display for WakeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHarness => formatter.write_str("this version does not know its harness"),
            Self::NoRoute(Harness::ClaudeCode | Harness::OpenCode) => {
                formatter.write_str("its hooks have not said where it takes messages")
            }
            Self::NoRoute(Harness::Codex | Harness::Kiro) => {
                formatter.write_str("its harness needs no route")
            }
            Self::NoRoute(Harness::Antigravity) => formatter.write_str(
                "only the commands of its agent know how to reach it, and none of them was ork",
            ),
            Self::NoWaiter(ork) => {
                write!(formatter, "it has no `{ork} mail wait` running")
            }
            Self::NotLocal => formatter.write_str("its address is not on this machine"),
            Self::NoProgram(program) => {
                write!(formatter, "there is no `{program}` on the PATH")
            }
            Self::Call(error) => write!(formatter, "its harness {error}"),
        }
    }
}

impl error::Error for WakeError {}

//! Waking an idle session. Every harness here takes a text from another process into the queue of
//! an open session, which starts a turn with it.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;
use std::time::Duration;
use std::{error, fmt};

use serde_json::json;

use crate::Harness;
use crate::process::{CallError, run};

/// How long a session may take to accept a text on its socket.
const PATIENCE: Duration = Duration::from_secs(3);

/// Where Claude Code takes texts for a session.
const SOCKET: &str = "CLAUDE_CODE_MESSAGING_SOCKET";

/// The program that takes them for Antigravity. It finds the session's server by the other two.
const AGENTAPI: &str = "ANTIGRAVITY_AGENTAPI_EXE";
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
    /// The program of Codex, which takes the texts for its sessions.
    pub codex: Option<&'a Path>,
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
    Call(CallError),
}

impl WakeError {
    /// True when another program could not wake the session either. A command of an agent can run in a
    /// sandbox, where it reaches nobody.
    pub fn is_final(&self) -> bool {
        matches!(
            self,
            Self::NoHarness | Self::NoRoute(Harness::ClaudeCode | Harness::Antigravity)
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
            Self::Codex => &[],
            Self::Antigravity => &[AGENTAPI, SERVER, TOKEN],
        }
    }

    /// Hands a text to an idle session. That it was accepted does not mean that the session has
    /// read it: Antigravity accepts one for a session that does not exist, too.
    pub fn wake(self, notice: &Notice<'_>) -> Result<(), WakeError> {
        let no_route = || WakeError::NoRoute(self);
        match self {
            Self::ClaudeCode => {
                let socket = notice.route.get(SOCKET).ok_or_else(no_route)?;
                post(Path::new(socket), notice).map_err(CallError::Broken)?;
            }
            Self::Codex => {
                let mut codex = Command::new(notice.codex.ok_or_else(no_route)?);
                codex.args(["queue", "--thread", notice.to, "--message", notice.text]);
                match notice.home {
                    Some(home) => codex.env("CODEX_HOME", home),
                    // The one here belongs to the sender.
                    None => codex.env_remove("CODEX_HOME"),
                };
                run(&mut codex)?;
            }
            Self::Antigravity => {
                let mut agy = Command::new(notice.route.get(AGENTAPI).ok_or_else(no_route)?);
                agy.args(["agentapi", "send-message", notice.to, notice.text]);
                agy.envs(notice.route);
                run(&mut agy)?;
            }
        }
        Ok(())
    }
}

/// Writes a line to the socket of a Claude Code session, which does not answer.
fn post(socket: &Path, notice: &Notice<'_>) -> io::Result<()> {
    let line = json!({
        "type": "user",
        "from": notice.from,
        "message": { "role": "user", "content": notice.text },
    });
    let mut stream = UnixStream::connect(socket)?;
    stream.set_write_timeout(Some(PATIENCE))?;
    stream.write_all(format!("{line}\n").as_bytes())
}

impl fmt::Display for WakeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHarness => formatter.write_str("this version does not know its harness"),
            Self::NoRoute(Harness::ClaudeCode) => {
                formatter.write_str("its hooks have not said where it takes messages")
            }
            Self::NoRoute(Harness::Codex) => formatter.write_str("there is no `codex` on the PATH"),
            Self::NoRoute(Harness::Antigravity) => formatter.write_str(
                "only the commands of its agent know how to reach it, and none of them was ork",
            ),
            Self::Call(error) => write!(formatter, "its harness {error}"),
        }
    }
}

impl error::Error for WakeError {}

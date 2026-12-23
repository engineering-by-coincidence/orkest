//! The command line, as types.

use std::ffi::OsString;

use clap::{Parser, Subcommand};
use ork_harness::{Harness, Worker};

/// Upper bound on top-level commands. Raising it is a change of its own.
#[cfg(test)]
const MAX_COMMANDS: usize = 12;

/// Coordinates coding agents from several vendors on one codebase.
#[derive(Debug, Parser)]
#[command(name = "ork", version, propagate_version = true)]
pub(crate) struct Cli {
    /// Print the report as JSON.
    #[arg(long, global = true)]
    pub(crate) json: bool,

    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Say what this session is doing, for the other agents.
    Focus {
        /// A few words. An empty text takes them away.
        #[arg(required = true)]
        text: Vec<String>,
    },
    /// Run a heavy command when no other one is running.
    Gate {
        /// The command and its arguments.
        #[arg(last = true, required = true)]
        command: Vec<OsString>,
    },
    /// Answer a harness hook. Harnesses call this; people do not.
    Hook {
        /// The harness that calls: claude-code, codex or antigravity.
        #[arg(value_parser = harness)]
        harness: Harness,
    },
    /// Send mail to other sessions, and read theirs.
    Mail {
        #[command(subcommand)]
        action: MailAction,
    },
    /// Serve presence and mail as MCP tools. Harnesses start this; people do not.
    Mcp {
        /// The harness that starts it: claude-code, codex or antigravity.
        #[arg(value_parser = harness)]
        harness: Harness,
    },
    /// List the models that each CLI on this machine offers, by their exact names.
    Models {
        /// Ask only this one: claude-code, codex, antigravity, opencode or kiro.
        #[arg(value_parser = worker)]
        harness: Option<Worker>,
    },
    /// Show where ork keeps its state.
    Paths,
    /// Install the hooks and the MCP server in every harness on this machine.
    Setup {
        /// Change nothing, and fail if a part is missing or will not work.
        #[arg(long, conflicts_with = "remove")]
        check: bool,
        /// Take them out again.
        #[arg(long)]
        remove: bool,
    },
    /// Show which sessions are open and who is inside the gate.
    Status,
}

#[derive(Debug, Subcommand)]
pub(crate) enum MailAction {
    /// Mark messages as read, so that no hook shows them again.
    Ack {
        /// The ids that the messages came with.
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// Show the messages that this session has not read.
    Read,
    /// Send a message.
    Send {
        /// Let it wait until the other agent reads something anyway.
        #[arg(long)]
        quiet: bool,
        /// The name of a session, or "project" for every other one in this project.
        to: String,
        /// The message, or "-" to take it from standard input.
        #[arg(required = true, allow_hyphen_values = true)]
        text: Vec<String>,
    },
    /// Wait until there is a message, and show it.
    Wait {
        /// How long to wait at most.
        #[arg(long = "for", value_name = "SECONDS", default_value_t = 60)]
        seconds: u64,
    },
}

fn harness(name: &str) -> Result<Harness, String> {
    let names = Harness::ALL.map(Harness::name);
    Harness::from_name(name).ok_or_else(|| format!("the harnesses are {}", names.join(", ")))
}

fn worker(name: &str) -> Result<Worker, String> {
    let names = Worker::ALL.map(Worker::name);
    Worker::from_name(name).ok_or_else(|| format!("the harnesses are {}", names.join(", ")))
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::{Cli, MAX_COMMANDS};

    #[test]
    fn the_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn the_command_count_stays_within_the_cap() {
        let count = Cli::command().get_subcommands().count();
        assert!(
            count <= MAX_COMMANDS,
            "{count} top-level commands, the cap is {MAX_COMMANDS}"
        );
    }
}

//! The command line, as types.

use std::ffi::OsString;

use clap::{Parser, Subcommand};
use ork_harness::Harness;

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
    /// Show where ork keeps its state.
    Paths,
    /// Install the hooks in every harness on this machine.
    Setup {
        /// Change nothing, and fail if a hook is missing or will not run.
        #[arg(long, conflicts_with = "remove")]
        check: bool,
        /// Take the hooks out again.
        #[arg(long)]
        remove: bool,
    },
    /// Show which sessions are open and who is inside the gate.
    Status,
}

fn harness(name: &str) -> Result<Harness, String> {
    let mut all = Harness::ALL.into_iter();
    all.find(|harness| harness.name() == name).ok_or_else(|| {
        format!(
            "the harnesses are {}",
            Harness::ALL.map(Harness::name).join(", ")
        )
    })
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

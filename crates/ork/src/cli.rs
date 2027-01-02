//! The command line, as types.

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use clap::{Args, Parser, Subcommand};
use ork_harness::{Harness, Worker};

/// Upper bound on top-level commands. Raising it is a change of its own.
#[cfg(test)]
const MAX_COMMANDS: usize = 13;

/// Coordinates coding agents from several vendors on one codebase.
#[derive(Debug, Parser)]
#[command(name = "ork", version, propagate_version = true)]
pub(crate) struct Cli {
    /// Print the report as JSON, if the command has one.
    #[arg(long, global = true)]
    pub(crate) json: bool,

    /// Do it on another machine, over SSH. The user names the hosts that can be reached.
    #[arg(long, global = true, value_name = "HOST")]
    pub(crate) on: Option<String>,

    /// What the machine that asks calls this one. Set by the program there, as the next one is.
    #[arg(long, global = true, hide = true, value_name = "HOST")]
    pub(crate) asked_as: Option<String>,

    /// The session that asks, and its machine.
    #[arg(
        long,
        global = true,
        hide = true,
        value_name = "NAME@HOST",
        requires = "asked_as"
    )]
    pub(crate) asked_by: Option<String>,

    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Ask another model, which can read here but change nothing.
    Consult {
        /// Let the model look things up on the web.
        #[arg(long)]
        web: bool,
        #[command(flatten)]
        request: Request,
    },
    /// Say what this session is doing, for the other agents.
    Focus {
        /// A few words. An empty text takes them away.
        #[arg(required = true)]
        text: Vec<String>,
    },
    /// Queue a build, test or check. Coordinate independent jobs across harnesses.
    Gate(GateOptions),
    /// Answer a harness hook. Harnesses call this; people do not.
    Hook {
        /// The harness that calls: claude-code, codex, antigravity, opencode or kiro.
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
        #[arg(value_parser = mcp_harness)]
        harness: Harness,
    },
    /// List the models that each CLI on this machine offers, by their exact names.
    Models {
        /// Ask only this one: claude-code, codex, antigravity, opencode or kiro.
        #[arg(value_parser = worker)]
        harness: Option<Worker>,
    },
    /// Show where this program keeps its state.
    Paths,
    /// Show the quota left on each account on this machine.
    Quota {
        /// Ask every account, even when its last answer is fresh.
        #[arg(long, conflicts_with = "cached")]
        refresh: bool,
        /// Show saved answers without asking any account.
        #[arg(long)]
        cached: bool,
        #[arg(long, hide = true, requires = "session", value_parser = harness)]
        harness: Option<Harness>,
        #[arg(long, hide = true, requires = "harness")]
        session: Option<String>,
        /// Read one Herdr session's cached window label without probing its account.
        #[arg(long, hide = true, requires = "session", conflicts_with_all = ["on", "refresh", "cached"])]
        label: bool,
    },
    /// Hand a task to another model, which works here by itself.
    ///
    /// It can take long, so let this run in the background. What the CLI of the worker refuses when
    /// nobody can be asked is not done.
    #[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
    Run {
        /// Let it work in a pane of Herdr beside this one, where its user sees it and can type to it.
        /// This ends with its first turn or after the time limit, and its session stays open.
        #[arg(long, conflicts_with = "after")]
        pane: bool,
        #[command(subcommand)]
        action: Option<RunAction>,
        #[command(flatten)]
        request: Option<Request>,
    },
    /// Install the hooks and the MCP server in every harness on this machine.
    Setup {
        /// Change nothing, and fail if a part is missing or will not work.
        #[arg(long, conflicts_with = "remove")]
        check: bool,
        /// Take them out again.
        #[arg(long)]
        remove: bool,
    },
    /// Show which sessions are open, what others do for them, and who is inside the gate.
    Status,
    /// List the other worktrees of this repository, and why each one is still there.
    ///
    /// Agents add them in `.worktrees/`. A finished one goes by itself: when everything in it is
    /// committed and on a remote or squash-merged, nobody works there, and it was idle for three days.
    /// Its branch stays. `git worktree lock` keeps one.
    Worktree {
        /// List those of every repository where this has removed some or looked for them.
        #[arg(long)]
        all: bool,
        /// Remove what is finished. A hook starts this once a day.
        #[arg(long, hide = true)]
        tidy: bool,
    },
}

#[derive(Args, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "clap validates the mutually exclusive gate flags before dispatch"
)]
#[command(group(clap::ArgGroup::new("control")
    .args(["stats", "pause", "resume", "handoff", "checkpoint"])
    .conflicts_with_all(["command", "exclusive", "benchmark", "urgent"])))]
pub(crate) struct GateOptions {
    /// Compare waits, failures and concurrent runtime over the last 90 days.
    #[arg(long)]
    pub(crate) stats: bool,
    /// Ask sessions to save their next step and hold new work until --resume.
    #[arg(long)]
    pub(crate) pause: bool,
    /// Allow new work again and keep the last handoff.
    #[arg(long)]
    pub(crate) resume: bool,
    /// Show the latest resume points, including sessions still waiting to check in.
    #[arg(long)]
    pub(crate) handoff: bool,
    /// Save this session's resume point during a pause.
    #[arg(long, value_name = "NEXT_STEP")]
    pub(crate) checkpoint: Option<String>,
    /// Run alone, for example when using shared services.
    #[arg(long)]
    pub(crate) exclusive: bool,
    /// Wait up to 30s for exclusive access and a quiet host. Exit 75 if deferred.
    #[arg(long)]
    pub(crate) benchmark: bool,
    /// Ask agents to yield the next turn for this benchmark. Still check host load.
    #[arg(long)]
    pub(crate) urgent: bool,
    /// The command and its arguments.
    #[arg(last = true, required_unless_present = "control")]
    pub(crate) command: Vec<OsString>,
}

/// What a session wants from another harness.
#[derive(Args, Debug)]
pub(crate) struct Request {
    /// The one to ask: claude-code, codex, antigravity, opencode or kiro.
    #[arg(long, value_parser = worker, required_unless_present = "after")]
    pub(crate) harness: Option<Worker>,
    /// The model, by a name that the command `models` lists.
    #[arg(long, required_unless_present = "after")]
    pub(crate) model: Option<String>,
    /// How hard the model thinks, if it can be told.
    #[arg(long)]
    pub(crate) effort: Option<String>,
    /// Go on with an earlier one, by its number. The harness, model, effort and directory stay the
    /// same, so leave them out.
    #[arg(long, value_name = "NUMBER", conflicts_with_all = ["harness", "model", "effort", "directory"])]
    pub(crate) after: Option<u32>,
    /// Where it works, if not in this directory.
    #[arg(long = "in", value_name = "DIRECTORY")]
    pub(crate) directory: Option<PathBuf>,
    /// Stop it after this time, such as 90s, 45m or 2h.
    #[arg(long, value_name = "TIME", value_parser = time, default_value = "1h")]
    pub(crate) limit: Duration,
    /// What to tell it. A "-" at the end adds what comes on standard input.
    #[arg(required = true)]
    pub(crate) text: Vec<String>,
}

/// What someone can do about a run that is going on. A consultation is one as well.
#[derive(Debug, Subcommand)]
pub(crate) enum RunAction {
    /// Show what a worker does, until it has ended.
    Follow {
        /// The number of the run.
        id: u32,
        /// Open pages in this terminal: an overview, the activity and the raw output.
        #[arg(long)]
        view: bool,
    },
    /// Interrupt a worker to tell it something. It remembers everything, and goes on. One in a
    /// pane is not interrupted, and reads it as mail.
    Steer {
        /// The number of the run.
        id: u32,
        /// What to tell it. A "-" at the end adds what comes on standard input.
        #[arg(required = true)]
        text: Vec<String>,
    },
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
        /// Only for news that can wait: an idle agent does not wake up for it. Never for an answer.
        #[arg(long)]
        quiet: bool,
        /// The name or id of a session, or "project" for every other one in this project.
        #[arg(long, value_name = "TO")]
        to: Option<String>,
        /// The recipient (unless --to names it) and the message, or "-" to take it from standard input.
        #[arg(required = true, allow_hyphen_values = true, value_name = "TEXT")]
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

fn mcp_harness(name: &str) -> Result<Harness, String> {
    let allowed = [Harness::ClaudeCode, Harness::Codex, Harness::Antigravity];
    allowed
        .into_iter()
        .find(|it| it.name() == name)
        .ok_or_else(|| {
            let names = allowed.map(Harness::name);
            format!("the harnesses are {}", names.join(", "))
        })
}

fn worker(name: &str) -> Result<Worker, String> {
    let names = Worker::ALL.map(Worker::name);
    Worker::from_name(name).ok_or_else(|| format!("the harnesses are {}", names.join(", ")))
}

fn time(text: &str) -> Result<Duration, String> {
    let units = [('s', 1), ('m', 60), ('h', 3600)];
    let seconds = units.into_iter().find_map(|(unit, seconds)| {
        let number: u64 = text.strip_suffix(unit)?.parse().ok()?;
        number.checked_mul(seconds)
    });
    let time = seconds.map(Duration::from_secs);
    time.ok_or_else(|| "write it like 90s, 45m or 2h".to_owned())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use clap::CommandFactory;

    use super::{Cli, MAX_COMMANDS, time};

    #[test]
    fn a_time_has_a_unit() {
        for (text, seconds) in [("90s", 90), ("45m", 2700), ("2h", 7200)] {
            assert_eq!(time(text), Ok(Duration::from_secs(seconds)));
        }
        for text in ["90", "m", "-1s", "1.5h", "1d", "", "99999999999999999999h"] {
            assert!(time(text).is_err(), "{text}");
        }
    }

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

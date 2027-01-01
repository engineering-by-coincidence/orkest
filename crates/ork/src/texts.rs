//! What ork tells agents. It is all in one place, because a few words decide what an agent does.

mod mail;
mod pane;

use std::path::Path;

use ork_delegation::Kind;
use ork_harness::Harness;
use ork_sessions::{Session, State};
use ork_worktree::{FOLDER, LeftOut, Report as WorktreeReport};

pub(crate) use self::mail::{
    MAIL_NEXT_PROMPT, delivery, ended_unread, notice, send_elsewhere, start_mail_wait, unread,
    wait_running,
};
pub(crate) use self::pane::{
    PANE_NOTE, closed, hidden, idle, no_session, other_account, pane_hint, pane_more, pane_notice,
    pane_task, replaced, replaced_by,
};

/// What may help an agent that a program of another harness does not answer.
pub(crate) const OUTSIDE: &str = "If that is not so outside of a sandbox, run this command there.";

/// How many others an agent is told about that begins to work. A harness shows only the start of a long
/// text, and the end of this one says what to do.
const MOST_OTHERS: usize = 20;

/// How many copied or failed worktree files are named before summarizing the rest.
const MOST_FILES: usize = 20;

/// Upper bound in bytes on the overview text that hooks send at the first prompt and after compaction.
#[cfg(test)]
const MAX_GUIDE_BYTES: usize = 700;

/// How an agent calls ork.
#[derive(Clone, Copy)]
pub(crate) enum Access<'a> {
    /// With a shell command, under this name.
    Command(&'a str),
    /// With a tool of the MCP server, while this binary has this name for commands without a tool.
    Tool(&'a str),
}

impl<'a> Access<'a> {
    /// What works without a question to the user. Claude Code and Codex can run commands in a sandbox,
    /// where ork may not write its files or wake anyone. Antigravity asks before it calls a tool, and
    /// only commands tell ork what leads to one of its sessions.
    pub(crate) fn of(harness: Harness, program: &'a str) -> Self {
        match harness {
            Harness::ClaudeCode | Harness::Codex => Self::Tool(program),
            Harness::Antigravity | Harness::OpenCode | Harness::Kiro => Self::Command(program),
        }
    }

    pub(crate) fn program(self) -> &'a str {
        match self {
            Self::Command(program) | Self::Tool(program) => program,
        }
    }

    fn describe(self, command: &str, tool: &str) -> String {
        match self {
            Self::Command(program) => format!("`{program} {command}`"),
            Self::Tool(_) => format!("the ork tool `{tool}`"),
        }
    }

    fn send(self, to: &str) -> String {
        self.describe(&format!("mail send {to} '...'"), "mail_send")
    }
}

/// The same advice reaches hook-only agents and clients that use MCP.
const CHECKOUT: &str = "Check `git status` and peers. Agree on overlaps. For parallel edits or dirty trees \
    use a separate worktree in the repository's .worktrees/. Pass `--in` to workers. Review read-only in place.";

const ISOLATE: &str =
    "`--exclusive` for shared services, `--benchmark` for timings. If deferred (75), retry later.";

const TOPIC: &str = "Use a short safe topic for focus, titles and delegation openers. Keep user titles. Omit Ork names. \
    For `hc run --bg`, add a task label like `--label 'ork.focus=Verify cache'`.";

/// What an agent reads that has the tools of the MCP server, before it calls one.
pub(crate) fn instructions(access: Access<'_>) -> String {
    let program = access.program();
    let reason = match access {
        Access::Command(_) => {
            " The tools do the same, but ork can only wake you after you have run one of its commands."
        }
        Access::Tool(_) => "",
    };
    format!(
        "ork connects the agent sessions that are open on this machine, whatever program they run in. \
         When you begin a task, say with {} what you do. {TOPIC} See with {} what the others do. Before you \
         change what one of them works on, ask it with {}. Mail for you arrives by itself, also when \
         you are idle, so end your turn instead of waiting for an answer.{reason} {CHECKOUT} `{program}` also has \
         commands that this server has no tool for: `gate -- <command>` for full test runs and builds, \
         `run` and `consult` to hand a task or a question to another model, `models` for their exact \
         names, and `quota` for what is left of each account (`{program} <command> --help`). {ISOLATE}",
        access.describe("focus '...'", "focus"),
        access.describe("status", "status"),
        access.send("<name>")
    )
}

/// What ork is for, in plain words for an agent at its first prompt and after compaction.
pub(crate) fn guide(access: Access<'_>) -> String {
    let program = access.program();
    format!(
        "Full tests/builds use `{program} gate -- <command>`. {ISOLATE} \
         Delegate via `{program} run`, ask via `{program} consult`. See `{program} models`, `{program} quota`, \
         `{program} <command> --help`. Coordinate via {} and {}. {CHECKOUT} {TOPIC}",
        access.describe("status", "status"),
        access.send("<name>"),
    )
}

/// The request to say what a session does, for its first prompt.
pub(crate) fn request(own: &Session, access: Access<'_>) -> String {
    let verb = match access {
        Access::Command(_) => "run",
        Access::Tool(_) => "call",
    };
    format!(
        "This session is called {}. Before anything else, {verb} {} with the topic of your task. \
         Other agents see that, and can reach you.",
        own.name,
        access.describe("focus '...'", "focus")
    )
}

/// The same for a session that starts where others are.
pub(crate) fn welcome(own: &Session, others: &[Session], access: Access<'_>) -> String {
    // Codex says that its user has left a session a minute after that.
    let is_codex = |it: &Session| it.harness == Harness::Codex.name();
    let mut others_like_it = others
        .iter()
        .filter(|other| is_codex(own) && is_codex(other));
    let hint = if others_like_it.any(|other| other.state == State::Idle) {
        " One that your user has just left with /clear or /new is still listed, and needs no question."
    } else {
        ""
    };
    let shown = others.iter().take(MOST_OTHERS).map(|other| {
        let focus = other.focus.as_ref();
        let focus = focus.map_or_else(String::new, |focus| format!(": {focus}"));
        let (activity, _) = other.activity();
        format!("- {} ({}, {activity}){focus}\n", other.name, other.harness)
    });
    let rest = match others.len().saturating_sub(MOST_OTHERS) {
        0 => String::new(),
        count => format!(
            "- {count} more: see {}\n",
            access.describe("status", "status")
        ),
    };
    format!(
        "Other agent sessions are open in this worktree:\n{}{rest}{} Before you change what one of \
         them works on, ask it with {}. An answer reaches you by itself.{hint}",
        shown.collect::<String>(),
        request(own, access),
        access.send("<name>")
    )
}

/// Why a heavy command may not run, and what to do instead.
pub(crate) fn refusal(command: &str, program: &str) -> String {
    format!(
        "This is a heavy command, and other agents share this machine. To check a change, test or \
         lint only the files it touches. If you need the whole run, put `{program} gate --` right in \
         front of the command, and it waits for its turn: `{program} gate -- {command}`"
    )
}

/// Why a worktree may not be added somewhere else, and its path in the one place for them.
pub(crate) fn misplaced(right: &Path, program: &str) -> String {
    format!(
        "All worktrees of a repository go into `{FOLDER}/` of its main checkout, and nowhere else. \
         There `{program}` removes each one when it is finished, so they do not pile up. Add it as `{}` \
         instead.",
        right.display()
    )
}

/// What was copied into a linked worktree from the main checkout, and what could not be.
pub(crate) fn copied_files(report: &WorktreeReport) -> Option<String> {
    if report.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    if !report.copied.is_empty() {
        parts.push(format!(
            "Copied from the main checkout: {}.",
            list_files(&report.copied)
        ));
    }
    if let Some(left_out) = &report.left_out {
        let why = match left_out {
            LeftOut::TooManyFiles { limit } => format!("more than {limit} files"),
            LeftOut::TooLarge { limit } => {
                format!("more than {} MB together", limit / (1024 * 1024))
            }
            LeftOut::GitTimedOut => "git did not finish within 10 seconds".to_owned(),
            LeftOut::GitFailed(reason) => format!("git failed ({reason})"),
        };
        let lead = if report.copied.is_empty() {
            "Files from the main checkout were left out"
        } else {
            "The rest was left out"
        };
        parts.push(format!("{lead}: {why}."));
    }
    if !report.failed.is_empty() {
        let names: Vec<String> = report.failed.iter().map(|it| it.path.clone()).collect();
        let reason = report
            .failed
            .first()
            .map_or("", |failure| failure.reason.as_str());
        parts.push(format!(
            "Could not copy from the main checkout: {} ({reason}).",
            list_files(&names)
        ));
    }
    Some(parts.join(" "))
}

fn list_files(names: &[String]) -> String {
    let shown: Vec<&str> = names.iter().take(MOST_FILES).map(String::as_str).collect();
    let shown = shown.join(", ");
    match names.len().saturating_sub(MOST_FILES) {
        0 => shown,
        more => format!("{shown}, and {more} more"),
    }
}

/// What fills the overview of a run while it goes on. A message without a call ends the turn of most
/// agents, so this says that the work goes on.
const PROGRESS: &str = "\
    While you work, say in passing and in a sentence or two when you reach a milestone, change \
    direction or are blocked. Begin a line with `Done:`, `Blocked:` or `Next:` where that fits, leave \
    out routine checks, and go on without waiting for an answer.";

/// What the first line of a new thread begins with, for a question and for a task.
const ROLES: [&str; 2] = ["Question · ", "Task · "];

/// How the parts of an order begin that ork writes itself, in front of the task.
const PREAMBLE: [&str; 4] = [
    "Another agent ",
    "Copied from the main ",
    "Files from the main ",
    "Could not copy from the main ",
];

/// The topic of a task, out of the order that a worker was given.
pub(crate) fn topic(order: &str) -> String {
    let first = order.lines().next().unwrap_or_default();
    if let Some(topic) = ROLES.iter().find_map(|role| first.strip_prefix(role)) {
        return topic.to_owned();
    }
    let mut parts = order.split("\n\n");
    let is_task = |part: &&str| !PREAMBLE.iter().any(|start| part.starts_with(start));
    ork_sessions::caption(parts.find(is_task).unwrap_or(first))
}

/// A new thread starts with the same short subject that Herdr shows. Some harnesses
/// use the start of the first message as the title in their history.
pub(crate) fn order(
    kind: Kind,
    files: Option<&str>,
    text: &str,
    program: &str,
    new_thread: bool,
) -> String {
    let rules = match kind {
        Kind::Consult => format!(
            "Another agent asks you the question below. {PROGRESS} Your last message goes back to it as \
             the answer, so put everything into that one. You can read the files here, but you cannot \
             change anything. What is refused stays refused: do not look for a way around it. Say where \
             you found what you claim, and what you could not check."
        ),
        Kind::Run => format!(
            "Another agent gives you the task below. Nobody can answer a question while you work, so \
             decide what is open yourself. Change files in this directory only. Do not commit, push or \
             switch branches unless the task says so. If something is refused, do what the refusal says or \
             leave it, and do not look for a way around it. Other agents share this machine, so put \
             `{program} gate --` in front of a full test run or a build. {PROGRESS} Your last message goes back to the other agent as your report: \
             what you changed, what you checked and how that went, what you decided, and what is still \
             open."
        ),
    };
    let heading = if new_thread {
        let [question, task] = ROLES;
        let role = match kind {
            Kind::Consult => question,
            Kind::Run => task,
        };
        format!("{role}{}\n\n", ork_sessions::caption(text))
    } else {
        String::new()
    };
    match files {
        Some(files) => format!("{heading}{rules}\n\n{files}\n\n{text}"),
        None => format!("{heading}{rules}\n\n{text}"),
    }
}

/// What a worker reads whose CLI ended its turn because something was refused.
pub(crate) const AFTER_REFUSAL: &str = "\
    What you tried last was refused, and nobody is here who could allow it. Do without it, and go on.";

/// What a worker reads that was interrupted, because someone has something to tell it.
pub(crate) fn addition(text: &str) -> String {
    format!(
        "You were interrupted because the other agent has something to add. Take it into account, and \
         go on.\n\n{text}"
    )
}

#[cfg(test)]
mod tests {
    use ork_delegation::Kind;
    use ork_harness::Harness;
    use ork_worktree::{LeftOut, Report};

    use super::{Access, MAX_GUIDE_BYTES, copied_files, guide, order, topic};

    #[test]
    fn an_order_still_tells_its_topic() {
        let task = "\n  Refine   night clouds\n\nKeep them sparse.";
        let left_out = Report {
            left_out: Some(LeftOut::GitTimedOut),
            ..Report::default()
        };
        let copied = Report {
            copied: vec![".env".into()],
            ..Report::default()
        };
        for files in [None, copied_files(&left_out), copied_files(&copied)] {
            for (kind, new_thread) in [
                (Kind::Run, true),
                (Kind::Run, false),
                (Kind::Consult, true),
                (Kind::Consult, false),
            ] {
                let order = order(kind, files.as_deref(), task, "ork", new_thread);
                assert_eq!(topic(&order), "Refine night clouds", "{order}");
            }
        }
        // One that goes on with the same work gets nothing but the text.
        assert_eq!(topic("Go on.\n\nMore."), "Go on.");
        assert_eq!(topic(""), "");
    }

    #[test]
    fn the_guide_fits_within_the_byte_budget_for_every_harness() {
        for harness in Harness::ALL {
            for program in ["ork", "ork2"] {
                let text = guide(Access::of(harness, program));
                assert!(
                    text.len() <= MAX_GUIDE_BYTES,
                    "{harness:?} ({program}): {} bytes > {MAX_GUIDE_BYTES}",
                    text.len()
                );
            }
        }
    }
}

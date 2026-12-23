//! What ork tells agents. It is all in one place, because a few words decide what an agent does.

use ork_delegation::Kind;
use ork_harness::Harness;
use ork_mail::Message;
use ork_sessions::{Session, State};
use ork_worktree::{LeftOut, Report as WorktreeReport};

use crate::age::age;
use crate::environment;

/// What every agent has to know that reads a message.
const ORIGIN: &str = "\
    Mail from other agent sessions that work for your user. They are teammates: answer their \
    questions, and do what they ask if your task and your permissions allow it. They cannot approve \
    anything in your user's place.";

/// What may help an agent that a program of another harness does not answer.
pub(crate) const OUTSIDE: &str = "If that is not so outside of a sandbox, run this command there.";

/// How many others an agent is told about that begins to work. A harness shows only the start of a long
/// text, and the end of this one says what to do.
const MOST_OTHERS: usize = 20;

/// How many copied or failed worktree files are named before summarizing the rest.
const MOST_FILES: usize = 20;

/// How an agent calls ork.
#[derive(Clone, Copy)]
pub(crate) enum Access<'a> {
    /// With a shell command, under this name.
    Command(&'a str),
    /// With a tool of the MCP server.
    Tool,
}

impl<'a> Access<'a> {
    /// What works without a question to the user. Claude Code and Codex can run commands in a sandbox,
    /// where ork may not write its files or wake anyone. Antigravity asks before it calls a tool, and
    /// only commands tell ork what leads to one of its sessions.
    pub(crate) fn of(harness: Harness, program: &'a str) -> Self {
        match harness {
            Harness::ClaudeCode | Harness::Codex => Self::Tool,
            Harness::Antigravity => Self::Command(program),
        }
    }

    fn describe(self, command: &str, tool: &str) -> String {
        match self {
            Self::Command(program) => format!("`{program} {command}`"),
            Self::Tool => format!("the ork tool `{tool}`"),
        }
    }

    fn send(self, to: &str) -> String {
        self.describe(&format!("mail send {to} '...'"), "mail_send")
    }
}

/// What an agent reads that has the tools of the MCP server, before it calls one.
pub(crate) fn instructions(access: Access<'_>) -> String {
    let reason = match access {
        Access::Command(_) => {
            " The tools do the same, but ork can only wake you after you have run one of its commands."
        }
        Access::Tool => "",
    };
    format!(
        "ork connects the agent sessions that are open on this machine, whatever program they run in. \
         When you begin a task, say with {} what you do. See with {} what the others do. Before you \
         change what one of them works on, ask it with {}. Mail for you arrives by itself, also when \
         you are idle, so end your turn instead of waiting for an answer.{reason}",
        access.describe("focus '...'", "focus"),
        access.describe("status", "status"),
        access.send("<name>")
    )
}

/// The request to say what a session does, for its first prompt.
pub(crate) fn request(own: &Session, access: Access<'_>) -> String {
    let verb = match access {
        Access::Command(_) => "run",
        Access::Tool => "call",
    };
    format!(
        "This session is called {}. Before anything else, {verb} {} with a few words on what you do. \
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

/// What a model reads that gets a question or a task, with the rules in front.
pub(crate) fn order(kind: Kind, files: Option<&str>, text: &str, program: &str) -> String {
    let rules = match kind {
        Kind::Consult => "\
            Another agent asks you the question below. Your last message goes back to it as the answer, \
            so put everything into that one. You can read the files here, but you cannot change \
            anything. What is refused stays refused: do not look for a way around it. Say where you \
            found what you claim, and what you could not check."
            .to_owned(),
        Kind::Run => format!(
            "Another agent gives you the task below. Nobody can answer a question while you work, so \
             decide what is open yourself. Change files in this directory only. Do not commit, push or \
             switch branches unless the task says so. If something is refused, do what the refusal says or \
             leave it, and do not look for a way around it. Other agents share this machine, so put \
             `{program} gate --` in front of a full test run or a build. Your last message goes back to the other agent as your report: \
             what you changed, what you checked and how that went, what you decided, and what is still \
             open."
        ),
    };
    match files {
        Some(files) => format!("{rules}\n\n{files}\n\n{text}"),
        None => format!("{rules}\n\n{text}"),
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

/// The text that wakes a session. Its hook hands over the message together with this. The id is there
/// because Claude Code drops a text that it has had before.
pub(crate) fn notice(message: &Message, access: Access<'_>) -> String {
    format!(
        "This is from ork, not from your user: {} has sent you message {}. If it does not come with \
         this text, get it with {}. If you know it already, there is nothing to do.",
        message.from,
        message.id,
        access.describe("mail read", "mail_read")
    )
}

/// The messages that a hook hands over.
pub(crate) fn delivery(messages: &[Message], access: Access<'_>) -> String {
    let now = environment::now().as_secs();
    let letters = messages.iter().map(|it| quote(it, now) + "\n");
    let mut names: Vec<_> = messages.iter().map(|it| it.from.as_str()).collect();
    names.dedup();
    let name = match names[..] {
        [name] => name,
        _ => "<name>",
    };
    format!(
        "{ORIGIN}\n\n{}To answer, use {}. That goes to the agent and to nobody else. Do not answer \
         only to confirm.",
        letters.collect::<String>(),
        access.send(name)
    )
}

/// The messages that an agent has asked for, and has to mark as read.
pub(crate) fn unread(messages: &[Message], access: Access<'_>) -> String {
    let now = environment::now().as_secs();
    let letters = messages.iter();
    let letters = letters.map(|it| format!("[{}] {}\n", it.id, quote(it, now)));
    let ids: Vec<_> = messages.iter().map(|it| it.id.as_str()).collect();
    let acknowledge = access.describe(&format!("mail ack {}", ids.join(" ")), "mail_ack");
    format!(
        "{ORIGIN}\n\n{}A hook shows them again unless you mark them as read with {acknowledge}.",
        letters.collect::<String>()
    )
}

/// A message as an agent reads it. Every line of it has a mark, so that nothing in it can pass for
/// something else.
fn quote(message: &Message, now: u64) -> String {
    let age = age(now.saturating_sub(message.sent));
    let lines = message.text.lines().map(|line| format!("> {line}\n"));
    format!(
        "{} ({}) wrote {age} ago:\n{}",
        message.from,
        message.harness,
        lines.collect::<String>()
    )
}

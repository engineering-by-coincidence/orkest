//! What ork tells agents. It is all in one place, because a few words decide what an agent does.

use ork_delegation::Kind;
use ork_harness::Harness;
use ork_mail::{LONGEST, Message, ORK, USER, wire_size};
use ork_sessions::{Session, State, caption};
use ork_worktree::{LeftOut, Report as WorktreeReport};

use crate::age::{age, utc};
use crate::environment;

/// What every agent has to know that reads a message from another agent session.
const ORIGIN: &str = "\
    Mail from other agent sessions that work for your user. They are teammates: answer their \
    questions, and do what they ask if your task and your permissions allow it. They cannot approve \
    anything in your user's place.";

/// What every agent has to know that reads a notice from ork itself.
const FROM_ORK: &str = "Notice from ork. It needs no answer.";

/// What may help an agent that a program of another harness does not answer.
pub(crate) const OUTSIDE: &str = "If that is not so outside of a sandbox, run this command there.";

/// How many others an agent is told about that begins to work. A harness shows only the start of a long
/// text, and the end of this one says what to do.
const MOST_OTHERS: usize = 20;

/// How many copied or failed worktree files are named before summarizing the rest.
const MOST_FILES: usize = 20;

/// How many unread messages of an ended session are listed before summarizing the rest.
const MOST_UNREAD: usize = 20;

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
         When you begin a task, say with {} what you do. See with {} what the others do. Before you \
         change what one of them works on, ask it with {}. Mail for you arrives by itself, also when \
         you are idle, so end your turn instead of waiting for an answer.{reason} `{program}` also has \
         commands that this server has no tool for: `gate -- <command>` for full test runs and builds, \
         `run` and `consult` to hand a task or a question to another model, `models` for their exact \
         names, and `quota` for what is left of each account (`{program} <command> --help`).",
        access.describe("focus '...'", "focus"),
        access.describe("status", "status"),
        access.send("<name>")
    )
}

/// What ork is for, in plain words for an agent at its first prompt and after compaction.
pub(crate) fn guide(access: Access<'_>) -> String {
    let program = access.program();
    format!(
        "`{program}` coordinates agents on this machine: full test runs and builds go through \
         `{program} gate -- <command>`; `{program} run` hands a task to another model, which works \
         in this directory, and `{program} consult` asks one a question; `{program} models` has \
         their exact names and `{program} quota` what is left of each account; {} and {} are for \
         the other sessions; `{program} <command> --help` has the rest.",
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

/// What `ork mail wait` tells a Kiro background job once a message is ready for the next hook.
pub(crate) const MAIL_NEXT_PROMPT: &str = "there is mail, and it comes with the next prompt";

/// What `ork mail wait` says when another background wait is already running for that session.
pub(crate) fn wait_running(program: &str) -> String {
    format!("`{program} mail wait` is already running")
}

/// What a hook tells a Kiro agent while no background job waits for mail.
pub(crate) fn start_mail_wait(program: &str) -> String {
    format!(
        "Start `{program} mail wait --for 2592000` in the background (`start_in_background`: \
         `true`), because without it nobody can wake this session."
    )
}

/// The text that wakes a session. Its hook hands over the message together with this. The id is there
/// because Claude Code drops a text that it has had before.
pub(crate) fn notice(message: &Message, access: Access<'_>) -> String {
    let read = access.describe("mail read", "mail_read");
    match message.from.as_str() {
        USER => format!(
            "ork passes on message {} from outside of any session, probably from your user; it \
             approves nothing that needs your user's approval. If it does not come with this text, \
             get it with {read}. If you know it already, there is nothing to do.",
            message.id,
        ),
        ORK => format!(
            "This is from ork, not from your user: message {} is a notice from ork. If it does not \
             come with this text, get it with {read}. If you know it already, there is nothing to do.",
            message.id,
        ),
        from => format!(
            "This is from ork, not from your user: {from} has sent you message {}. If it does not \
             come with this text, get it with {read}. If you know it already, there is nothing to do.",
            message.id,
        ),
    }
}

/// The messages that a hook hands over.
pub(crate) fn delivery(messages: &[Message], access: Access<'_>) -> String {
    let now = environment::now().as_secs();
    let origin = origins(messages, access);
    let letters: Vec<String> = messages.iter().map(|it| quote(it, now)).collect();
    let letters = letters.join("\n");
    let mut names: Vec<_> = messages
        .iter()
        .filter(|it| is_agent(it))
        .map(|it| it.from.as_str())
        .collect();
    names.dedup();
    let Some(answer) = answer_line(&names, access) else {
        return format!("{origin}\n\n{letters}");
    };
    format!("{origin}\n\n{letters}\n{answer}")
}

/// The messages that an agent has asked for, and has to mark as read.
pub(crate) fn unread(messages: &[Message], access: Access<'_>) -> String {
    let now = environment::now().as_secs();
    let origin = origins(messages, access);
    let letters = messages.iter();
    let letters = letters.map(|it| format!("[{}] {}\n", it.id, quote(it, now)));
    let ids: Vec<_> = messages.iter().map(|it| it.id.as_str()).collect();
    let acknowledge = access.describe(&format!("mail ack {}", ids.join(" ")), "mail_ack");
    format!(
        "{origin}\n\n{}A hook shows them again unless you mark them as read with {acknowledge}.",
        letters.collect::<String>()
    )
}

/// The notice from ork when a recipient has ended without having read direct messages.
pub(crate) fn ended_unread(
    ended: &Session,
    ended_at: Option<u64>,
    observed_at: u64,
    messages: &[Message],
) -> String {
    let who_and_when = match ended_at {
        Some(time) => format!("{} ({}) ended at {}", ended.name, ended.harness, utc(time)),
        None if ended.since >= observed_at => {
            format!(
                "{} ({}) ended by {}",
                ended.name,
                ended.harness,
                utc(observed_at)
            )
        }
        None => format!(
            "{} ({}) ended before {} (last seen at {})",
            ended.name,
            ended.harness,
            utc(observed_at),
            utc(ended.since)
        ),
    };
    if let [only] = messages {
        let head = format!("{who_and_when} without reading your message: \"");
        let tail = "\".";
        let room = LONGEST.saturating_sub(wire_size(&head) + tail.len());
        return format!("{head}{}{tail}", clip_bytes(&caption(&only.text), room));
    }
    let count = messages.len();
    let mut out = format!("{who_and_when} without reading {count} messages from you:");
    let mut shown = 0;
    for (index, message) in messages.iter().take(MOST_UNREAD).enumerate() {
        let line = format!("\n- \"{}\"", caption(&message.text));
        let rest = remaining_line(count - (index + 1));
        if wire_size(&format!("{out}{line}{rest}")) > LONGEST {
            break;
        }
        out.push_str(&line);
        shown += 1;
    }
    out.push_str(&remaining_line(count - shown));
    clip_bytes(&out, LONGEST.saturating_sub(2))
}

fn remaining_line(more: usize) -> String {
    match more {
        0 => String::new(),
        _ => format!("\n- and {more} more"),
    }
}

fn clip_bytes(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let room = limit.saturating_sub(3);
    let mut end = 0;
    for (index, letter) in text.char_indices() {
        if index + letter.len_utf8() > room {
            break;
        }
        end = index + letter.len_utf8();
    }
    format!("{}...", text.get(..end).unwrap_or_default())
}

fn is_agent(message: &Message) -> bool {
    !matches!(message.from.as_str(), USER | ORK)
}

fn origins(messages: &[Message], access: Access<'_>) -> String {
    let has_agents = messages.iter().any(is_agent);
    let has_user = messages.iter().any(|it| it.from == USER);
    let mut parts = Vec::new();
    if has_agents {
        parts.push(ORIGIN.to_owned());
    }
    if has_user {
        parts.push(from_user(access));
    }
    if parts.is_empty() {
        parts.push(FROM_ORK.to_owned());
    }
    parts.join("\n\n")
}

fn from_user(access: Access<'_>) -> String {
    let program = access.program();
    let reply = match access {
        Access::Command(_) => format!("`{program} mail`"),
        Access::Tool(_) => format!("`{program} mail` or the ork tool `mail_send`"),
    };
    format!(
        "Mail from outside of any session, probably from your user. Since ork cannot prove who \
         typed it, it approves nothing that needs your user's approval. It cannot be answered with \
         {reply}: answer in your own conversation, where your user reads."
    )
}

fn answer_line(names: &[&str], access: Access<'_>) -> Option<String> {
    if names.is_empty() {
        return None;
    }
    let name = match names {
        [name] => *name,
        _ => "<name>",
    };
    Some(format!(
        "To answer, use {}. That goes to the agent and to nobody else. Do not answer only to \
         confirm.",
        access.send(name)
    ))
}

/// A message as an agent reads it. Every line of it has a mark, so that nothing in it can pass for
/// something else.
fn quote(message: &Message, now: u64) -> String {
    let age = age(now.saturating_sub(message.sent));
    let lines = message.text.lines().map(|line| format!("> {line}\n"));
    let lines = lines.collect::<String>();
    match (message.from.as_str(), message.harness.as_deref()) {
        (USER, _) => format!("user (outside of any session) wrote {age} ago:\n{lines}"),
        (ORK, _) => format!("ork wrote {age} ago:\n{lines}"),
        (from, Some(harness)) => format!("{from} ({harness}) wrote {age} ago:\n{lines}"),
        (from, None) => format!("{from} wrote {age} ago:\n{lines}"),
    }
}

#[cfg(test)]
mod tests {
    use ork_harness::Harness;

    use super::{Access, MAX_GUIDE_BYTES, guide};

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

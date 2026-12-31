//! How a CLI is started for one turn without a person.

use std::process::Command;

use serde_json::json;

use crate::worker::{Launcher, Worker};

/// What the agent of `opencode` may do. The last rule that fits decides, and these come after those of
/// its user. A tool of an MCP server has a name of its own, so it is not allowed either.
const OPENCODE_READS: &str = r#"{"permission":{"*":"deny","read":{"*":"allow","*.env":"deny","*.env.*":"deny","*.env.example":"allow"},"grep":"allow","glob":"allow","list":"allow"},"share":"disabled","autoupdate":false}"#;
const OPENCODE_SEARCHES: &str = r#"{"permission":{"*":"deny","read":{"*":"allow","*.env":"deny","*.env.*":"deny","*.env.example":"allow"},"grep":"allow","glob":"allow","list":"allow","webfetch":"allow","websearch":"allow"},"share":"disabled","autoupdate":false}"#;
pub(crate) const OPENCODE_WORKS: &str = r#"{"permission":{"*":"deny","read":{"*":"allow","*.env":"deny","*.env.*":"deny","*.env.example":"allow"},"grep":"allow","glob":"allow","list":"allow","edit":"allow","bash":"allow","todowrite":"allow"},"share":"disabled","autoupdate":false}"#;

/// What the agent of `agy` may not do. Such rules win over what its user allows, and unlike a refusal
/// of the mode for plans they do not end the turn.
const ANTIGRAVITY_READS: &str =
    r#"{"permissions":{"deny":["write_file(*)","command(*)","execute_url(*)","mcp(*)"]}}"#;
pub(crate) const ANTIGRAVITY_WORKS: &str = r#"{"permissions":{"deny":["mcp(*)"]}}"#;

/// What `claude` does not do when its agent can only read. A hook of the user could write.
const CLAUDE_CODE_READS: &str = r#"{"disableAllHooks":true}"#;

/// How `codex` treats what its agent wants to do. The settings go in one by one, because a session that
/// is resumed takes no options for them.
const CODEX_READS: [&str; 3] = [
    r#"sandbox_mode="read-only""#, r#"approval_policy="never""#, r#"web_search="disabled""#,
];
const CODEX_SEARCHES: [&str; 3] = [
    r#"sandbox_mode="read-only""#, r#"approval_policy="never""#, r#"web_search="live""#,
];
const CODEX_WORKS: [&str; 3] = [
    r#"sandbox_mode="workspace-write""#,
    r#"approval_policy="on-request""#,
    r#"approvals_reviewer="auto_review""#,
];

/// What `kiro-cli` goes ahead with. The rest needs an approval, and it is refused without a person.
const KIRO_READS: &str = "--trust-tools=fs_read,grep,glob";
const KIRO_SEARCHES: &str = "--trust-tools=fs_read,grep,glob,web_search,web_fetch";
pub(crate) const KIRO_WORKS: &str = "--trust-tools=fs_read,grep,glob,fs_write,shell";

/// One turn of a worker.
#[derive(Clone, Copy, Debug)]
pub struct Turn<'a> {
    /// False when it can only read. Otherwise it works in the automatic mode of its CLI, which refuses
    /// what looks harmful.
    pub may_write: bool,
    /// True when a consultation may look things up on the web.
    pub may_search: bool,
    pub model: &'a str,
    pub effort: Option<&'a str>,
    /// The session of an earlier turn that this one goes on with.
    pub session: Option<&'a str>,
    pub text: &'a str,
}

impl Launcher {
    /// The command for a turn and what it reads on its standard input.
    pub fn turn(&self, turn: &Turn<'_>) -> (Command, String) {
        let mut command = self.command();
        let mut input = turn.text.to_owned();
        match self.worker {
            Worker::ClaudeCode => claude_code(&mut command, turn),
            Worker::Codex => codex(&mut command, turn),
            Worker::Antigravity => {
                antigravity(&mut command, turn);
                let message = json!({ "event": "user", "message": { "content": turn.text } });
                input = format!("{message}\n");
            }
            Worker::OpenCode => opencode(&mut command, turn),
            Worker::Kiro => kiro(&mut command, turn),
        }
        (command, input)
    }
}

fn claude_code(command: &mut Command, turn: &Turn<'_>) {
    command.args([
        "-p", "--output-format", "stream-json", "--verbose", "--strict-mcp-config", "--model",
        turn.model,
    ]);
    if turn.may_write {
        command.args(["--permission-mode", "auto", "--permission-prompts", "none"]);
    } else if turn.may_search {
        command.args([
            "--permission-mode",
            "dontAsk",
            "--tools",
            "Read,Grep,Glob,WebSearch,WebFetch",
            "--allowedTools",
            "WebSearch,WebFetch",
            "--settings",
            CLAUDE_CODE_READS,
        ]);
    } else {
        command.args([
            "--permission-mode", "dontAsk", "--tools", "Read,Grep,Glob", "--settings",
            CLAUDE_CODE_READS,
        ]);
    }
    add(command, "--effort", turn.effort);
    add(command, "--resume", turn.session);
}

fn codex(command: &mut Command, turn: &Turn<'_>) {
    command.arg("exec");
    if let Some(session) = turn.session {
        command.args(["resume", session]);
    }
    command.args([
        "--json", "--skip-git-repo-check", "--disable", "apps", "--disable", "plugins", "--model",
        turn.model,
    ]);
    let settings = if turn.may_write {
        &CODEX_WORKS[..]
    } else {
        // Its hooks do not run then, but there is no other way to switch all MCP servers off.
        command.arg("--ignore-user-config");
        if turn.may_search {
            &CODEX_SEARCHES[..]
        } else {
            &CODEX_READS[..]
        }
    };
    for setting in settings {
        command.args(["-c", setting]);
    }
    if let Some(effort) = turn.effort {
        command.args(["-c", &format!("model_reasoning_effort=\"{effort}\"")]);
    }
    command.arg("-");
}

fn antigravity(command: &mut Command, turn: &Turn<'_>) {
    let (mode, settings) = if turn.may_write {
        ("auto", ANTIGRAVITY_WORKS)
    } else {
        ("plan", ANTIGRAVITY_READS)
    };
    command.args([
        "--print=", "--input-format", "stream-json", "--output-format", "stream-json", "--mode",
        mode, "--settings", settings, "--model", turn.model,
    ]);
    add(command, "--effort", turn.effort);
    add(command, "--conversation", turn.session);
}

fn opencode(command: &mut Command, turn: &Turn<'_>) {
    let effort = turn.effort.map(|effort| format!("#{effort}"));
    let model = turn.model.to_owned() + &effort.unwrap_or_default();
    command.args([
        "run", "--standalone", "--format", "json", "--thinking", "--model", &model,
    ]);
    if turn.may_write {
        command
            .args(["--agent", "build", "--auto"])
            .env("OPENCODE_CONFIG_CONTENT", OPENCODE_WORKS);
    } else {
        let config = if turn.may_search {
            OPENCODE_SEARCHES
        } else {
            OPENCODE_READS
        };
        command
            .args(["--agent", "plan"])
            .env("OPENCODE_CONFIG_CONTENT", config)
            // The project could allow more in its own configuration.
            .env("OPENCODE_DISABLE_PROJECT_CONFIG", "1");
    }
    add(command, "--session", turn.session);
}

fn kiro(command: &mut Command, turn: &Turn<'_>) {
    command.args([
        "chat", "--no-interactive", "--agent-engine", "v3", "--output-format", "stream-json",
        "--model", turn.model,
    ]);
    // A session keeps its mode, so the usual one needs its name too.
    if turn.may_write {
        command.args(["--agent", "vibe", KIRO_WORKS]);
    } else {
        let tools = if turn.may_search {
            KIRO_SEARCHES
        } else {
            KIRO_READS
        };
        // In a project that it does not trust, no hook runs, not even one of the user.
        command.args(["--agent", "plan", tools, "--workspace-trust", "untrusted"]);
    }
    add(command, "--effort", turn.effort);
    add(command, "--resume-id", turn.session);
}

/// Adds an option that has a value.
fn add(command: &mut Command, option: &str, value: Option<&str>) {
    if let Some(value) = value {
        command.args([option, value]);
    }
}

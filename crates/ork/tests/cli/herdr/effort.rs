//! The effort on a terminal and in `ork status` when its user changes it, and when Herdr misses it.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::core::StandInCore;
use super::{ID, patch, send_in};
use crate::harness::{event, session};
use crate::support::Sandbox;

/// A session in the terminal `t7`, with a transcript that its harness writes.
struct Window {
    sandbox: Sandbox,
    core: StandInCore,
    harness: &'static str,
    transcript: PathBuf,
}

impl Window {
    fn open(harness: &'static str) -> Self {
        let sandbox = Sandbox::new();
        let core = StandInCore::start(&sandbox);
        core.add_own_terminal("t7", Path::new("/"));
        let transcript = sandbox.path("transcript.jsonl");
        fs::write(&transcript, "").expect("the transcript can be written");
        Self {
            sandbox,
            core,
            harness,
            transcript,
        }
    }

    fn notes(&self, rows: &[Value]) {
        let file = OpenOptions::new().append(true).open(&self.transcript);
        let mut file = file.expect("the transcript is there");
        for row in rows {
            writeln!(file, "{row}").expect("the transcript can be written");
        }
    }

    fn sends(&self, name: &str, other: Value) {
        self.sends_to(&self.core, name, other);
    }

    fn sends_to(&self, core: &StandInCore, name: &str, other: Value) {
        let mut event = event(name, ID, other);
        let fields = event.as_object_mut().expect("the event is an object");
        fields.insert("transcript_path".to_owned(), json!(self.transcript));
        let run = send_in(&self.sandbox, core, "t7", self.harness, &event);
        assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""));
    }

    /// The effort on the terminal.
    fn label(&self) -> Option<String> {
        self.core.labels("t7").get("ork.effort").cloned()
    }

    /// The effort on file, and the one that its user has chosen since.
    fn listed(&self) -> (Value, Value) {
        let listed = session(&self.sandbox);
        let field = |name: &str| listed.get(name).cloned().unwrap_or_default();
        (field("effort"), field("chosen_effort"))
    }

    fn row(&self) -> String {
        self.sandbox.ork(&["status"]).stdout
    }
}

fn level(name: &str) -> Value {
    json!({ "model": "claude-haiku-5-5", "effort": { "level": name } })
}

/// What Claude Code notes when its user runs a command of its own.
fn local(text: &str) -> Value {
    json!({ "type": "user", "rowSource": "local", "message": { "role": "user", "content": text } })
}

fn command(name: &str, says: &str) -> [Value; 2] {
    [
        local(&format!("<command-name>/{name}</command-name>")),
        local(&format!(
            "<local-command-stdout>{says}</local-command-stdout>"
        )),
    ]
}

fn answer() -> Value {
    json!({ "type": "assistant", "message": { "role": "assistant", "content": [] } })
}

#[test]
fn a_level_chosen_between_two_turns_of_claude_code_shows_before_its_agent_answers() {
    let window = Window::open("claude-code");
    window.sends("UserPromptSubmit", Value::Null);
    window.notes(&[answer()]);
    window.sends("Stop", level("high"));
    assert_eq!(window.label().as_deref(), Some("high"));
    assert_eq!(window.listed(), (json!("high"), Value::Null));

    // No event tells of the command, but the transcript has it at once.
    window.notes(&command(
        "effort",
        "Set effort level to max (this session only): Maximum capability",
    ));
    assert_eq!(window.listed(), (json!("high"), json!("max")));
    assert!(window.row().contains("(max)"), "{}", window.row());

    window.sends("UserPromptSubmit", Value::Null);
    assert_eq!(window.label().as_deref(), Some("max"));
    assert_eq!(window.listed(), (json!("max"), Value::Null));

    // A shortcut leaves no row. After an answer, an older command says nothing about the level.
    window.notes(&[answer()]);
    window.sends("PostToolUse", level("low"));
    assert_eq!(window.listed(), (json!("low"), Value::Null));
    window.sends("UserPromptSubmit", Value::Null);
    assert_eq!(window.label().as_deref(), Some("low"));

    // The model picker sets both, or a model alone, whose level is not known yet.
    window.notes(&command(
        "model",
        "Set model to `Haiku 5.5` for this session only with `medium` effort",
    ));
    assert_eq!(window.listed(), (json!("low"), json!("medium")));
    window.notes(&command(
        "model",
        "Set model to `Opus 5.6` for this session only",
    ));
    assert_eq!(window.listed(), (json!("low"), Value::Null));
}

#[test]
fn a_claude_code_model_without_levels_takes_the_old_one_off() {
    let window = Window::open("claude-code");
    window.sends("UserPromptSubmit", Value::Null);
    window.sends("PostToolUse", level("high"));
    assert_eq!(window.label().as_deref(), Some("high"));

    // SessionStart names the model alone for every model, so it says nothing about the effort.
    let model = json!({ "model": "claude-haiku-4-5" });
    let mut resumed = model.clone();
    resumed["source"] = json!("resume");
    window.sends("SessionStart", resumed);
    assert_eq!(window.label().as_deref(), Some("high"));

    window.sends("UserPromptSubmit", Value::Null);
    window.sends("PostToolUse", model);
    assert_eq!(window.label(), None);
    assert_eq!(window.listed(), (Value::Null, Value::Null));
}

#[test]
fn a_level_chosen_in_codex_shows_in_the_middle_of_a_turn_and_while_it_is_idle() {
    let window = Window::open("codex");
    let turn = |effort: &str| json!({ "type": "turn_context", "payload": { "effort": effort } });
    let chosen = |effort: &str| {
        json!({ "type": "event_msg", "payload": {
            "type": "thread_settings_applied",
            "thread_settings": { "model": "gpt-6-luna", "reasoning_effort": effort },
        }})
    };
    window.notes(&[turn("ultra"), chosen("ultra")]);
    window.sends("UserPromptSubmit", Value::Null);
    assert_eq!(window.label().as_deref(), Some("ultra"));

    // Codex starts no new turn for it, so there is no other `turn_context` before the next prompt.
    window.notes(&[chosen("high")]);
    window.sends("PostToolUse", Value::Null);
    assert_eq!(window.label().as_deref(), Some("high"));

    window.sends("Stop", Value::Null);
    window.notes(&[chosen("low")]);
    assert_eq!(window.listed(), (json!("high"), json!("low")));
    window.notes(&[turn("low")]);
    window.sends("UserPromptSubmit", Value::Null);
    assert_eq!(window.label().as_deref(), Some("low"));
    assert_eq!(window.listed(), (json!("low"), Value::Null));
}

#[test]
fn a_label_that_herdr_missed_is_written_at_the_next_event_and_only_once() {
    let window = Window::open("claude-code");
    window.sends("UserPromptSubmit", level("high"));
    assert_eq!(window.label().as_deref(), Some("high"));

    // Herdr does not answer in time when the level changes.
    let stuck = StandInCore::silent(&window.sandbox);
    window.sends_to(&stuck, "PostToolUse", level("max"));
    assert_eq!(window.listed().0, "max");
    assert_eq!(window.label().as_deref(), Some("high"));

    // The next event changes nothing on file, and still brings the terminal up to date.
    window.core.clear_calls();
    window.sends("PostToolUse", level("max"));
    assert_eq!(
        window.core.label_patches(),
        patch("t7", "ork.effort", "max")
    );

    window.core.clear_calls();
    window.sends("PostToolUse", level("max"));
    assert_eq!(window.core.calls(), [] as [(String, Value); 0]);

    // The event of a sub-agent does it too.
    window.sends_to(&stuck, "PostToolUse", level("low"));
    let sub_agent = json!({ "agent_id": "sub-1" });
    window.sends("SubagentStop", sub_agent);
    assert_eq!(window.label().as_deref(), Some("low"));
}

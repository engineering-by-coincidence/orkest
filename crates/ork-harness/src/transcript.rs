//! The effort that a harness keeps in a file, where it changes before an event tells of it.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

use crate::{Effort, Harness};

/// The most bytes read from the end of a transcript.
const TAIL: u64 = 256 * 1024;

impl Harness {
    /// The effort that the user of a session has chosen last, if its harness notes that at once.
    pub fn chosen_effort(
        self,
        session: &str,
        transcript: Option<&Path>,
        home: Option<&Path>,
    ) -> Option<Effort> {
        match self {
            Self::ClaudeCode => claude_effort(transcript?),
            Self::Codex => codex_effort(transcript?),
            Self::Kiro => Some(crate::kiro::session_meta(home?, session).1)
                .filter(|effort| *effort != Effort::Unchanged),
            Self::Antigravity | Self::OpenCode => None,
        }
    }
}

/// The effort in the last `turn_context` or `thread_settings_applied` row. Codex writes the second
/// alone when its user changes the level, also in the middle of a turn.
fn codex_effort(path: &Path) -> Option<Effort> {
    let tail = tail(path)?;
    let level = rows(&tail, &["turn_context", "thread_settings_applied"])
        .find_map(|row| codex_level(&row))?;
    match level {
        Value::Null => Some(Effort::Default),
        Value::String(level) if level.is_empty() => Some(Effort::Default),
        Value::String(level) => Some(Effort::Named(level)),
        _ => None,
    }
}

fn codex_level(row: &Value) -> Option<Value> {
    let payload = row.get("payload")?;
    match row.get("type")?.as_str()? {
        "turn_context" => Some(payload.get("effort").cloned().unwrap_or_default()),
        "event_msg" if payload.get("type")? == "thread_settings_applied" => payload
            .pointer("/thread_settings/reasoning_effort")
            .cloned(),
        _ => None,
    }
}

/// The effort in the last `/effort` or `/model` command, unless the agent has answered since. From
/// then on the events name the level, and a keyboard shortcut that leaves no row can have changed it.
fn claude_effort(path: &Path) -> Option<Effort> {
    let tail = tail(path)?;
    for row in rows(
        &tail,
        &["assistant", "local-command-stdout", "command-name"],
    ) {
        match row.get("type").and_then(Value::as_str) {
            Some("assistant") => return None,
            Some("user") if row.get("rowSource").is_some_and(|it| it == "local") => {}
            _ => continue,
        }
        let content = row.pointer("/message/content").and_then(Value::as_str);
        let text = content.unwrap_or_default();
        if let Some(level) = text
            .strip_prefix("<local-command-stdout>")
            .and_then(claude_level)
        {
            return Some(Effort::Named(level.to_owned()));
        }
        // The answer to it did not name a level, so what came before says nothing either.
        if ["/effort<", "/model<"]
            .iter()
            .any(|name| text.starts_with(&format!("<command-name>{name}")))
        {
            return None;
        }
    }
    None
}

/// The level in what Claude Code answers to `/effort` and to its model picker.
fn claude_level(answer: &str) -> Option<&str> {
    let level = if let Some(rest) = answer.strip_prefix("Set effort level to ") {
        rest.split(|it: char| !it.is_ascii_alphanumeric()).next()?
    } else {
        let (start, _) = answer
            .strip_prefix("Set model to ")?
            .split_once("` effort")?;
        start.rsplit_once("with `")?.1
    };
    Some(level).filter(|level| !level.is_empty() && *level != "auto")
}

/// The last rows of a transcript that hold one of these words, the newest first.
fn rows<'a>(tail: &'a str, words: &'a [&str]) -> impl Iterator<Item = Value> + 'a {
    tail.lines()
        .rev()
        .filter(|line| words.iter().any(|word| line.contains(word)))
        .filter_map(|line| serde_json::from_str(line).ok())
}

fn tail(path: &Path) -> Option<String> {
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let start = file.metadata().ok()?.len().saturating_sub(TAIL);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::{Value, json};

    use super::{TAIL, claude_effort, codex_effort};
    use crate::Effort;

    #[test]
    fn only_the_last_quarter_megabyte_is_read() {
        let directory = std::env::temp_dir().join(format!("ork-transcript-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let file = directory.join("session.jsonl");
        let path = file.as_path();

        assert_eq!(codex_effort(&directory), None);
        assert_eq!(codex_effort(path), None);

        let turn = |effort| {
            json!({ "type": "turn_context", "payload": { "model": "gpt-5.4", "effort": effort } })
                .to_string()
        };
        let filler = json!({ "type": "event", "text": "x".repeat(1000) }).to_string() + "\n";
        let big = filler.repeat(usize::try_from(TAIL / 1000 + 20).unwrap());

        // An old turn before the last 256 KB is out of reach.
        fs::write(&file, format!("{}\n{big}", turn(json!("low")))).unwrap();
        assert_eq!(codex_effort(path), None);

        // One near the end is found, even when the window cuts the first line in two.
        fs::write(&file, format!("{big}{}\n", turn(json!("high")))).unwrap();
        assert_eq!(codex_effort(path), Some(Effort::Named("high".to_owned())));

        // A later turn with null means the default effort.
        fs::write(
            &file,
            format!("{}\n{}\nnot json\n", turn(json!("high")), turn(json!(null))),
        )
        .unwrap();
        assert_eq!(codex_effort(path), Some(Effort::Default));

        // An odd value is ignored.
        fs::write(&file, format!("{}\n", turn(json!(42)))).unwrap();
        assert_eq!(codex_effort(path), None);

        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn a_claude_code_command_counts_until_the_agent_answers() {
        let file = std::env::temp_dir().join(format!("ork-claude-{}.jsonl", std::process::id()));
        let row = |kind: &str, source: Value, text: &str| {
            json!({ "type": kind, "rowSource": source, "message": { "content": text } }).to_string()
        };
        let local = |text: &str| row("user", json!("local"), text);
        let says = |text: &str| {
            local(&format!(
                "<local-command-stdout>{text}</local-command-stdout>"
            ))
        };
        let read = |rows: &[String]| {
            fs::write(&file, rows.join("\n")).unwrap();
            claude_effort(&file)
        };
        let named = |level: &str| Some(Effort::Named(level.to_owned()));
        let low = says("Set effort level to low (saved as your default for new sessions): Quick");
        let effort = local("<command-name>/effort</command-name>");
        let model = local("<command-name>/model</command-name>");
        let answer = row("assistant", Value::Null, "ok");

        assert_eq!(read(&[]), None);
        assert_eq!(
            read(&[answer.clone(), effort.clone(), low.clone()]),
            named("low")
        );
        assert_eq!(read(&[effort.clone(), low.clone(), answer]), None);
        let picked = says("Set model to `Haiku 5.5` for this session only with `high` effort");
        assert_eq!(read(&[low.clone(), model.clone(), picked]), named("high"));

        // An answer without a level hides the older ones. Another command does not.
        for unknown in [
            "Set model to `Opus 5.6`", "Set effort level to auto", "Not now",
        ] {
            assert_eq!(read(&[low.clone(), model.clone(), says(unknown)]), None);
        }
        let other = local("<command-name>/context</command-name>");
        assert_eq!(read(&[low.clone(), other, says("Context")]), named("low"));

        // What the user types or pastes is no command.
        assert_eq!(
            read(&[row(
                "user",
                Value::Null,
                "<local-command-stdout>Set effort level to max"
            )]),
            None
        );
        let _ = fs::remove_file(file);
    }
}

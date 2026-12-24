//! Kiro's own hook file (`hooks/ork.json`), and what its home says about a session.

use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path};

use serde::Serialize;
use serde_json::{Value, json};

use crate::event::BEFORE_TOOL;
use crate::file::{self, FileError};
use crate::hooks::{self, TIMEOUT, TIMEOUT_BEFORE_TOOL};
use crate::opencode::{Owned, apply, remove_if_present, write_one};
use crate::{Effort, Harness, Obstacle, Outcome, SetupError, Task};

const HOOKS_DIR: &str = "hooks";
const FILE: &str = "ork.json";
const LEASES: &str = "session-leases";
/// The client that a lease names when a window has the session open.
const WINDOW: &str = "kiro-cli";

#[derive(Serialize)]
struct HookFile<'a> {
    version: &'a str,
    hooks: Vec<Entry<'a>>,
}

#[derive(Serialize)]
struct Entry<'a> {
    name: &'a str,
    trigger: &'a str,
    timeout: u32,
    action: Action<'a>,
}

#[derive(Serialize)]
struct Action<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    command: &'a str,
}

pub(crate) fn handle(home: &Path, task: Task, ork: &Path) -> Result<Outcome, SetupError> {
    let dir = home.join(HOOKS_DIR);
    let path = dir.join(FILE);
    let command = hooks::command(Harness::Kiro, ork);
    let expected = render(&command);
    let state = inspect(&path, &expected, &command)?;
    apply(
        task,
        state,
        Obstacle::ForeignHooks,
        || {
            fs::create_dir_all(&dir).map_err(|err| file::access_error(&dir, err))?;
            write_one(&dir, FILE, &expected)
        },
        || remove_if_present(&path),
    )
}

fn render(command: &str) -> String {
    let entries = Harness::Kiro
        .events()
        .iter()
        .map(|&trigger| Entry {
            name: "ork",
            trigger,
            timeout: if trigger == BEFORE_TOOL {
                TIMEOUT_BEFORE_TOOL
            } else {
                TIMEOUT
            },
            action: Action {
                kind: "command",
                command,
            },
        })
        .collect();
    let doc = HookFile {
        version: "v1",
        hooks: entries,
    };
    let text = serde_json::to_string_pretty(&doc).unwrap_or_default();
    format!("{text}\n")
}

fn inspect(path: &Path, expected: &str, own_command: &str) -> Result<Owned, FileError> {
    match fs::symlink_metadata(path) {
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Owned::Missing),
        Err(err) => return Err(file::access_error(path, err)),
        Ok(meta) if !meta.file_type().is_file() => return Ok(Owned::Foreign),
        Ok(_) => {}
    }
    let text = fs::read_to_string(path).map_err(|err| file::access_error(path, err))?;
    if !is_own_file(&text, own_command) {
        return Ok(Owned::Foreign);
    }
    Ok(if text == expected {
        Owned::Current
    } else {
        Owned::Outdated
    })
}

fn is_own_file(text: &str, own_command: &str) -> bool {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    let Some(hooks) = map.get("hooks").and_then(Value::as_array) else {
        return false;
    };
    map.len() == 2
        && map.get("version") == Some(&json!("v1"))
        && !hooks.is_empty()
        && hooks.iter().all(|item| {
            item.pointer("/action/command")
                .and_then(Value::as_str)
                .is_some_and(|cmd| hooks::is_ours(Harness::Kiro, cmd, own_command))
        })
}

/// Model and effort from `sessions/<hash>/<session_id>/session.json` in Kiro's home.
pub(crate) fn session_meta(home: &Path, session: &str) -> (Option<String>, Effort) {
    let Some(value) = read_session_json(home, session) else {
        return (None, Effort::Unchanged);
    };
    let model = value
        .get("modelId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    let effort = match value.get("effortLevel") {
        None | Some(Value::Null) => Effort::Default,
        Some(Value::String(level)) if level.is_empty() || level == "default" => Effort::Default,
        Some(Value::String(level)) => Effort::Named(level.clone()),
        Some(_) => Effort::Unchanged,
    };
    (model, effort)
}

fn read_session_json(home: &Path, session: &str) -> Option<Value> {
    if !is_single_name(session) {
        return None;
    }
    let entries = fs::read_dir(home.join("sessions")).ok()?;
    for entry in entries.flatten() {
        let candidate = entry.path().join(session).join("session.json");
        if let Ok(bytes) = fs::read(candidate)
            && let Ok(value) = serde_json::from_slice::<Value>(&bytes)
        {
            return Some(value);
        }
    }
    None
}

/// The process of the window that has the session open. A run without one has a lease under another
/// name, and it would not end while a background job waits for mail.
pub(crate) fn window(home: &Path, session: &str) -> Option<u32> {
    if !is_single_name(session) {
        return None;
    }
    let lease = home.join(LEASES).join(format!("{session}.lease"));
    let lease: Value = serde_json::from_slice(&fs::read(lease).ok()?).ok()?;
    if lease.get("clientName").and_then(Value::as_str) != Some(WINDOW) {
        return None;
    }
    let process = lease.get("parentPid").and_then(Value::as_u64)?;
    u32::try_from(process).ok().filter(|process| *process > 0)
}

fn is_single_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none()
}

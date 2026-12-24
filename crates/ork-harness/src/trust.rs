//! Whether Codex will run a hook, asked of Codex itself.

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use crate::app_server::AppServer;
use crate::process::CallError;
use crate::{Harness, Obstacle};

/// What keeps the hooks with this command from running, according to Codex.
pub(crate) fn obstacle(
    codex: &Path,
    home: &Path,
    explicit_home: bool,
    command: &str,
) -> Option<Obstacle> {
    let Ok(hooks) = hooks(codex, home, explicit_home) else {
        return Some(Obstacle::Unknown);
    };
    let is_ours = |hook: &&Value| hook["command"] == command;
    let ours: Vec<_> = hooks.iter().filter(is_ours).collect();
    // It lists all that it knows of.
    let is_one_missing = ours.len() < Harness::Codex.events().len();
    let obstacle = ours.into_iter().find_map(obstacle_of);
    obstacle.or(is_one_missing.then_some(Obstacle::Off))
}

fn obstacle_of(hook: &Value) -> Option<Obstacle> {
    match hook["trustStatus"].as_str() {
        _ if hook["enabled"] != true => Some(Obstacle::Off),
        Some("trusted") => None,
        Some("untrusted" | "modified") => Some(Obstacle::Untrusted),
        _ => Some(Obstacle::Unknown),
    }
}

/// Every hook that Codex has loaded.
fn hooks(codex: &Path, home: &Path, explicit_home: bool) -> Result<Vec<Value>, CallError> {
    // Codex keys trust by source path. Explicitly naming the default home can
    // resolve symlinks differently, and an alternate account must not leak into it.
    let mut process = Command::new(codex);
    if explicit_home {
        process.env("CODEX_HOME", home);
    } else {
        process.env_remove("CODEX_HOME");
    }
    let mut server = AppServer::start(&mut process)?;
    let answer = server.ask("hooks/list", &json!({ "cwds": [home] }))?;
    let directories = answer.get("data").and_then(Value::as_array);
    let hooks = directories
        .into_iter()
        .flatten()
        .filter_map(|entry| entry["hooks"].as_array());
    Ok(hooks.flatten().cloned().collect())
}

//! Whether Codex will run a hook, asked of Codex itself.

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use crate::Obstacle;
use crate::app_server::AppServer;
use crate::process::CallError;

/// What keeps a hook with this command from running, according to Codex.
pub(crate) fn obstacle(codex: &Path, home: &Path, command: &str) -> Option<Obstacle> {
    let Ok(hooks) = hooks(codex, home) else {
        return Some(Obstacle::Unknown);
    };
    let mut ours = hooks.iter().filter(|hook| hook["command"] == command);
    let first = ours.next().map_or(Some(Obstacle::Off), obstacle_of);
    first.or_else(|| ours.find_map(obstacle_of))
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
fn hooks(codex: &Path, home: &Path) -> Result<Vec<Value>, CallError> {
    let mut server = AppServer::start(Command::new(codex).env("CODEX_HOME", home))?;
    let answer = server.ask("hooks/list", &json!({ "cwds": [home] }))?;
    let directories = answer.get("data").and_then(Value::as_array);
    let hooks = directories
        .into_iter()
        .flatten()
        .filter_map(|entry| entry["hooks"].as_array());
    Ok(hooks.flatten().cloned().collect())
}

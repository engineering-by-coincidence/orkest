//! The models that a CLI offers, asked of the CLI itself.

use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};

use crate::Worker;
use crate::app_server::AppServer;
use crate::process::{CallError, run_with};
use crate::worker::Launcher;

/// How long a CLI may take. The slowest one took 1.5 seconds in a test, but it can depend on its vendor.
const PATIENCE: Duration = Duration::from_secs(20);

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct Model {
    pub id: String,
    /// How hard it can be told to think. Empty if the CLI does not say.
    pub efforts: Vec<String>,
}

impl Worker {
    /// The models in the order of the CLI.
    pub fn models(self, launcher: &Launcher) -> Result<Vec<Model>, CallError> {
        let models = match self {
            Self::ClaudeCode => claude_code(launcher)?,
            Self::Codex => codex(launcher)?,
            Self::Antigravity => lines(launcher, |line| Some(line.split_once('\t')?.0))?,
            Self::OpenCode => lines(launcher, |line| line.contains('/').then_some(line))?,
            Self::Kiro => kiro(launcher)?,
        };
        if models.is_empty() {
            return Err(CallError::Refused("nothing about its models".to_owned()));
        }
        Ok(models)
    }
}

/// It has no command for this. It tells a program that drives it.
fn claude_code(launcher: &Launcher) -> Result<Vec<Model>, CallError> {
    let mut claude = launcher.command();
    claude.args([
        "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
        "--no-session-persistence", "--strict-mcp-config", "--settings",
        r#"{"disableAllHooks":true}"#,
    ]);
    let question = json!({
        "type": "control_request",
        "request_id": "1",
        "request": { "subtype": "initialize" },
    });
    let output = run_with(&mut claude, &format!("{question}\n"), PATIENCE)?;
    let messages = output.split(|byte| *byte == b'\n');
    let mut models: Vec<Model> = Vec::new();
    for message in messages.filter_map(|line| serde_json::from_slice::<Value>(line).ok()) {
        let offered = message.pointer("/response/response/models");
        for model in read(offered, "resolvedModel", "supportedEffortLevels") {
            // Its short names stand for models that it lists as well.
            if models.iter().all(|known| known.id != model.id) {
                models.push(model);
            }
        }
    }
    Ok(models)
}

fn codex(launcher: &Launcher) -> Result<Vec<Model>, CallError> {
    let mut server = AppServer::start(&mut launcher.command())?;
    let mut models = Vec::new();
    let mut question = json!({ "limit": 100 });
    loop {
        let page = server.ask("model/list", &question)?;
        let offered = page.get("data");
        models.extend(read(offered, "model", "supportedReasoningEfforts"));
        match page.get("nextCursor") {
            Some(Value::String(next)) => question = json!({ "limit": 100, "cursor": next }),
            _ => return Ok(models),
        }
    }
}

fn kiro(launcher: &Launcher) -> Result<Vec<Model>, CallError> {
    let mut kiro = launcher.command();
    kiro.args(["chat", "--list-models", "--format", "json"]);
    let output = run_with(&mut kiro, "", PATIENCE)?;
    let list: Option<Value> = serde_json::from_slice(&output).ok();
    let offered = list.as_ref().and_then(|list| list.get("models"));
    Ok(read(offered, "model_id", ""))
}

/// The models of a CLI that lists them in lines.
fn lines(launcher: &Launcher, id: impl Fn(&str) -> Option<&str>) -> Result<Vec<Model>, CallError> {
    let output = run_with(launcher.command().arg("models"), "", PATIENCE)?;
    let text = String::from_utf8_lossy(&output);
    let models = text.lines().filter_map(|line| {
        Some(Model {
            id: id(line.trim_end())?.to_owned(),
            efforts: Vec::new(),
        })
    });
    Ok(models.collect())
}

/// The models in a list of objects, by the names of the two fields.
fn read(list: Option<&Value>, id: &str, efforts: &str) -> Vec<Model> {
    let model = |entry: &Value| {
        let efforts = entry.get(efforts).and_then(Value::as_array);
        Some(Model {
            id: entry.get(id)?.as_str()?.to_owned(),
            efforts: efforts.into_iter().flatten().filter_map(effort).collect(),
        })
    };
    let entries = list.and_then(Value::as_array).into_iter().flatten();
    entries.filter_map(model).collect()
}

/// Codex describes each effort. Claude Code only names it.
fn effort(entry: &Value) -> Option<String> {
    let name = entry.get("reasoningEffort").unwrap_or(entry);
    name.as_str().map(str::to_owned)
}

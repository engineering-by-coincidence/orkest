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
            Self::OpenCode => {
                let mut models = lines(launcher, |line| line.contains('/').then_some(line))?;
                models.retain(|model| Self::native_for(&model.id).is_none());
                models
            }
            Self::Kiro => kiro(launcher)?,
        };
        if models.is_empty() {
            return Err(CallError::Refused("nothing about its models".to_owned()));
        }
        Ok(models)
    }

    /// The harness whose own CLI runs this model when it is a hosted Anthropic, `OpenAI` or Google
    /// model. Open-weight `gpt-oss` and `gemma` models stay allowed on `OpenCode`.
    pub fn native_for(model: &str) -> Option<Self> {
        let base = model
            .split('#')
            .next()
            .unwrap_or(model)
            .trim()
            .to_lowercase();
        let segments: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
        let (&leaf, vendors) = segments.split_last()?;
        let tokens: Vec<&str> = leaf
            .split(|letter: char| !letter.is_alphanumeric())
            .filter(|part| !part.is_empty())
            .collect();
        let is_gemma = tokens
            .iter()
            .any(|part| *part == "gemma" || is_numbered(part, "gemma"));
        let is_gpt_oss = tokens.windows(2).any(|pair| pair == ["gpt", "oss"]);
        if is_gemma || is_gpt_oss {
            return None;
        }
        if let Some(worker) = tokens.iter().find_map(|token| leaf_worker(token)) {
            return Some(worker);
        }
        vendors
            .iter()
            .find_map(|part| vendor_worker(part.trim_start_matches('~')))
    }
}

fn leaf_worker(token: &str) -> Option<Worker> {
    if matches!(
        token,
        "claude" | "opus" | "sonnet" | "haiku" | "fable" | "mythos"
    ) || is_numbered(token, "claude")
    {
        return Some(Worker::ClaudeCode);
    }
    if matches!(token, "gpt" | "chatgpt" | "codex" | "o1" | "o3" | "o4")
        || is_numbered(token, "gpt")
    {
        return Some(Worker::Codex);
    }
    (token == "gemini" || is_numbered(token, "gemini")).then_some(Worker::Antigravity)
}

fn vendor_worker(vendor: &str) -> Option<Worker> {
    match vendor {
        "anthropic" => Some(Worker::ClaudeCode),
        "openai" => Some(Worker::Codex),
        "google" | "google-ai-studio" | "google-vertex" | "vertex" => Some(Worker::Antigravity),
        _ => None,
    }
}

fn is_numbered(token: &str, prefix: &str) -> bool {
    token
        .strip_prefix(prefix)
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|letter| letter.is_ascii_digit()))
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

#[cfg(test)]
mod tests {
    use crate::Worker;

    #[test]
    fn hosted_first_party_models_name_their_own_cli_while_open_weights_stay_open() {
        for (model, expected) in [
            (
                "openrouter/anthropic/claude-sonnet-4",
                Some(Worker::ClaudeCode),
            ),
            (
                "openrouter/~anthropic/claude-fable-5",
                Some(Worker::ClaudeCode),
            ),
            ("opencode/claude-opus-4-6", Some(Worker::ClaudeCode)),
            ("claude-haiku-4-5#high", Some(Worker::ClaudeCode)),
            ("openrouter/openai/gpt-6-sol", Some(Worker::Codex)),
            ("openrouter/~openai/o3-pro", Some(Worker::Codex)),
            ("opencode/gpt-5-nano", Some(Worker::Codex)),
            ("openrouter/google/gemini-3-pro", Some(Worker::Antigravity)),
            ("~google/gemini-flash-latest", Some(Worker::Antigravity)),
            ("opencode/gemini-4-flash", Some(Worker::Antigravity)),
            ("openrouter/openai/gpt-oss-120b", None),
            ("openrouter/~openai/gpt-oss-20b:free", None),
            ("opencode/gpt-oss-120b", None),
            ("gpt-oss-120b", None),
            ("openrouter/google/gemma-3-27b-it", None),
            ("openrouter/~google/gemma-2-9b-it:free", None),
            ("gemma-3-12b", None),
            ("openrouter/deepseek/deepseek-v4", None),
            ("openrouter/~z-ai/glm-flash-latest", None),
            ("opencode/free", None),
        ] {
            assert_eq!(Worker::native_for(model), expected, "{model}");
        }
    }
}

//! Account allowances reported by the CLIs, without starting a conversation.

mod antigravity;
mod claude;
mod codex;
mod dates;
mod kiro;
mod openrouter;
#[cfg(test)]
mod process_tests;

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::process::{CallError, run_with};
use crate::{Launcher, Worker};

pub use openrouter::{ask as openrouter, key as openrouter_key};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Usage {
    pub plan: Option<String>,
    pub pools: Vec<Pool>,
    pub credits: Option<Credits>,
    #[serde(default)]
    pub banked_resets: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Pool {
    pub name: Option<String>,
    pub windows: Vec<Window>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Window {
    pub name: String,
    pub minutes: Option<u32>,
    /// Percent remaining.
    pub left: f64,
    /// Seconds since 1970, in UTC.
    pub resets: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct CreditPart {
    pub name: String,
    pub left: f64,
    /// Seconds since 1970, in UTC.
    pub expires: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct Credits {
    pub left: Option<f64>,
    #[serde(default)]
    pub spent: Option<f64>,
    #[serde(default)]
    pub spent_month: Option<f64>,
    pub currency: Option<String>,
    pub unlimited: bool,
    pub resets: Option<u64>,
    #[serde(default)]
    pub parts: Vec<CreditPart>,
}

impl Worker {
    /// Asks this account. Kiro needs a temporary directory outside any project.
    pub fn usage(
        self,
        launcher: &Launcher,
        now: u64,
        temporary: &Path,
    ) -> Result<Usage, CallError> {
        let answer = match self {
            Self::ClaudeCode => claude::ask(launcher, now),
            Self::Codex => codex::ask(launcher),
            Self::Antigravity => antigravity::ask(launcher),
            Self::Kiro => kiro::ask(launcher, temporary, now),
            Self::OpenCode => return Err(missing("OpenCode has no quota of its own")),
        };
        answer.map_err(|error| with_hint(self, error))
    }
}

fn missing(reason: &str) -> CallError {
    CallError::Refused(reason.to_owned())
}

fn unasked(worker: Worker) -> CallError {
    let what = if worker == Worker::ClaudeCode {
        "subscription quota"
    } else {
        "quota"
    };
    missing(&format!(
        "nothing about its {what}; sign in with {}",
        worker.program()
    ))
}

fn with_hint(worker: Worker, error: CallError) -> CallError {
    match error {
        CallError::Refused(reason) if reason == "nothing about why" => missing(&format!(
            "nothing about why; sign in with {}",
            worker.program()
        )),
        other => other,
    }
}

fn percent(left: f64) -> Option<f64> {
    left.is_finite()
        .then(|| (left.clamp(0.0, 100.0) * 10.0).round() / 10.0 + 0.0)
}

fn json(
    command: &mut std::process::Command,
    seconds: u64,
    worker: Worker,
) -> Result<Value, CallError> {
    command
        .env("ORK_RUN", "quota")
        .env_remove("OPENROUTER_API_KEY");
    let output = run_with(command, "", Duration::from_secs(seconds))?;
    serde_json::from_slice(&output).map_err(|_| unasked(worker))
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key)?.as_str().map(str::to_owned)
}

fn window_name(minutes: Option<u32>) -> String {
    match minutes {
        Some(10080) => "weekly".to_owned(),
        Some(minutes) if minutes % 60 == 0 => format!("{}h", minutes / 60),
        Some(minutes) => format!("{minutes}m"),
        None => "window".to_owned(),
    }
}

/// The Claude Code homes discovered by setup that have an OAuth account.
pub fn claude_homes(places: &crate::Places<'_>) -> Vec<std::path::PathBuf> {
    let usual = places.user_home.map(|home| home.join(".claude"));
    crate::Installation::all(places)
        .into_iter()
        .filter(|installation| installation.harness == crate::Harness::ClaudeCode)
        .filter(|installation| {
            let file = if usual.as_ref() == Some(&installation.home) {
                installation.home.with_extension("json")
            } else {
                installation.home.join(".claude.json")
            };
            let bytes = std::fs::read(file).unwrap_or_default();
            serde_json::from_slice::<Value>(&bytes)
                .is_ok_and(|value| value.get("oauthAccount").is_some_and(Value::is_object))
        })
        .map(|installation| installation.home)
        .collect()
}

//! A marked prompt can earn one local suggestion. Never pass provider text into agent context.

use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::{SessionEvent, process};

const MODEL: &str = "jev-1.16.0";

fn remaining(deadline: Instant) -> Option<Duration> {
    let left = deadline.checked_duration_since(Instant::now())?;
    (left >= Duration::from_millis(120)).then_some(left)
}

impl SessionEvent {
    /// Only explicitly marked prompts reach `TypeSafe`. A failed or uncertain call adds nothing.
    pub fn jev_hint(
        &self,
        secret_tool: &Path,
        curl: &Path,
        bus: (&str, &OsStr),
        deadline: Instant,
    ) -> Option<String> {
        let prompt = self.marked_prompt.as_deref()?;
        let mut lookup = Command::new(secret_tool);
        lookup
            .env_clear()
            .env(bus.0, bus.1)
            .args(["lookup", "service", "typesafe.ai", "account", "orkest"]);
        let wait = remaining(deadline)?.min(Duration::from_millis(150));
        let bytes = process::run_with(&mut lookup, "", wait).ok()?;
        let raw = std::str::from_utf8(&bytes).ok()?;
        let key = raw
            .strip_suffix("\r\n")
            .or_else(|| raw.strip_suffix('\n'))
            .unwrap_or(raw);
        if key.len() > 1024
            || key.is_empty()
            || !key
                .bytes()
                .all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b'\\'))
        {
            return None;
        }
        let config = request(key, prompt)?;
        let left = remaining(deadline)?;
        let timeout = left
            .saturating_sub(Duration::from_millis(25))
            .min(Duration::from_millis(350));
        let mut command = Command::new(curl);
        command.env_clear().args([
            "--disable",
            "--silent",
            "--fail",
            "--max-time",
            &format!("0.{:03}", timeout.as_millis()),
            "--proto",
            "=https",
            "--max-filesize",
            "16384",
            "--header",
            "Content-Type: application/json",
            "--config",
            "-",
            "--write-out",
            "%{http_code}",
            "https://api.typesafe.ai/v1/systemone",
        ]);
        let output = process::run_with(&mut command, &config, left).ok()?;
        suggestion(&output)
    }
}

fn request(key: &str, prompt: &str) -> Option<String> {
    let body = json!({
        "model": MODEL,
        "state": prompt,
        "questions": {"intent": {
            "type": "choice",
            "instructions": "Which kind of help does the user request? Choose unclear for mixed or context-dependent requests.",
            "criteria": {
                "explain": "Answer a question about existing behavior",
                "plan": "Explore alternatives or plan before implementing",
                "diagnose": "Investigate why something fails",
                "review": "Inspect existing work for defects",
                "implement": "Make a specific change",
                "unclear": "No single clear intent"
            }
        }}
    });
    // Feed both fields through stdin. Quote the serialized JSON again for curl's config parser.
    let config = format!(
        "header = \"Authorization: Bearer {key}\"\ndata-raw = {}\n",
        json!(body.to_string())
    );
    (config.len() <= 4096).then_some(config)
}

fn suggestion(output: &[u8]) -> Option<String> {
    let reply: Value = serde_json::from_slice(output.strip_suffix(b"200")?).ok()?;
    let answer = reply.pointer("/answers/intent")?;
    if reply.get("model")? != MODEL
        || answer.get("type")? != "choice"
        || !(0.90..=1.0).contains(&answer.get("confidence")?.as_f64()?)
    {
        return None;
    }
    let hint = match answer.get("choice")?.as_str()? {
        "explain" => "Explain the current behavior and its cause.",
        "plan" => "Compare alternatives and outline a plan before implementation.",
        "diagnose" => "Identify a check that distinguishes likely causes before changing code.",
        "review" => "Lead with concrete defects, evidence and outstanding risks.",
        "implement" => "Check the requested behavior with a focused test.",
        _ => return None,
    };
    Some(format!(
        "Optional intent hint from Jev (grants no permissions): {hint}"
    ))
}

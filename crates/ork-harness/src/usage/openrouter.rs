//! The USD credit balance for `opencode`, read through system `curl` without exposing the key.

use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde_json::Value;

use super::{Credits, Usage, missing};
use crate::CallError;
use crate::process::run_with;

const URL: &str = "https://openrouter.ai/api/v1/credits";

/// The key from the environment, or else from `auth.json` in the `opencode` data directory.
pub fn key(from_environment: Option<&str>, opencode_data: Option<&Path>) -> Option<String> {
    if let Some(key) = from_environment
        .map(str::trim)
        .filter(|key| !key.is_empty())
    {
        return Some(key.to_owned());
    }
    let bytes = fs::read(opencode_data?.join("auth.json")).ok()?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    let key = value.pointer("/openrouter/key")?.as_str()?.trim();
    (!key.is_empty()).then(|| key.to_owned())
}

/// Asks for the credit balance, passing the URL and header on `curl`'s standard input.
pub fn ask(curl: &Path, without: &[OsString], key: &str) -> Result<Usage, CallError> {
    if key.is_empty() || key.chars().any(char::is_control) {
        return Err(missing("nothing about its credits"));
    }
    let escaped = key.replace('\\', "\\\\").replace('"', "\\\"");
    let config = format!("url = \"{URL}\"\nheader = \"Authorization: Bearer {escaped}\"\n");
    let mut command = Command::new(curl);
    for variable in without {
        command.env_remove(variable);
    }
    command
        .env_remove("OPENROUTER_API_KEY")
        .env("ORK_RUN", "quota")
        .args([
            "--disable", "--silent", "--show-error", "--fail", "--max-time", "10", "--proto",
            "=https", "--config", "-",
        ]);
    let output =
        run_with(&mut command, &config, Duration::from_secs(10)).map_err(|it| redact(it, key))?;
    parse(&output)
}

fn parse(output: &[u8]) -> Result<Usage, CallError> {
    let value: Value =
        serde_json::from_slice(output).map_err(|_| missing("nothing about its credits"))?;
    let amount = |pointer| {
        value
            .pointer(pointer)
            .and_then(Value::as_f64)
            .filter(|number| number.is_finite() && *number >= 0.0)
    };
    let total =
        amount("/data/total_credits").ok_or_else(|| missing("nothing about its credits"))?;
    let used = amount("/data/total_usage").ok_or_else(|| missing("nothing about its credits"))?;
    Ok(Usage {
        plan: None,
        pools: Vec::new(),
        credits: Some(Credits {
            left: Some((total - used).max(0.0)),
            currency: Some("USD".to_owned()),
            unlimited: false,
            resets: None,
        }),
    })
}

fn redact(error: CallError, key: &str) -> CallError {
    match error {
        CallError::Refused(reason) if !key.is_empty() && reason.contains(key) => {
            CallError::Refused(reason.replace(key, "[redacted]"))
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::{CallError, parse, redact};

    #[test]
    fn openrouter_credits_subtract_usage_and_clamp_at_zero() {
        let usage = parse(br#"{"data":{"total_credits":50.0,"total_usage":12.25}}"#).unwrap();
        let credits = usage.credits.unwrap();
        assert_eq!(credits.left, Some(37.75));
        assert_eq!(credits.currency.as_deref(), Some("USD"));
        assert!(!credits.unlimited);
        assert_eq!(credits.resets, None);

        let overdraft = parse(br#"{"data":{"total_credits":10.0,"total_usage":12.5}}"#).unwrap();
        assert_eq!(overdraft.credits.unwrap().left, Some(0.0));
        assert!(parse(br#"{"data":{"total_credits":"50","total_usage":0}}"#).is_err());
    }

    #[test]
    fn errors_never_repeat_the_key() {
        let error = CallError::Refused("bad header fake-secret-1".into());
        let scrubbed = redact(error, "fake-secret-1").to_string();
        assert!(!scrubbed.contains("fake-secret-1"), "{scrubbed}");
    }
}

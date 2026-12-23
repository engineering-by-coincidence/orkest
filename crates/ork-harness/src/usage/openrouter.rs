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

const CREDITS_URL: &str = "https://openrouter.ai/api/v1/credits";
const KEY_URL: &str = "https://openrouter.ai/api/v1/key";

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
    let config = format!(
        "url = \"{KEY_URL}\"\nurl = \"{CREDITS_URL}\"\nheader = \"Authorization: Bearer {escaped}\"\n"
    );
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
    let mut total_credits = None;
    let mut total_usage = None;
    let mut key_usage = None;
    let mut usage_monthly = None;
    let mut limit_remaining = None;
    let mut has_limit = false;

    for item in serde_json::Deserializer::from_slice(output).into_iter::<Value>() {
        let value = item.map_err(|_| missing("nothing about its credits"))?;
        let Some(data) = value.get("data").filter(|it| it.is_object()) else {
            continue;
        };
        total_credits = total_credits.or_else(|| amount(data, "total_credits"));
        total_usage = total_usage.or_else(|| amount(data, "total_usage"));
        key_usage = key_usage.or_else(|| amount(data, "usage"));
        usage_monthly = usage_monthly.or_else(|| amount(data, "usage_monthly"));
        if data.get("limit").is_some_and(Value::is_number) {
            has_limit = true;
            limit_remaining = limit_remaining.or_else(|| signed_amount(data, "limit_remaining"));
        }
    }

    let account_left = match (total_credits, total_usage) {
        (Some(total), Some(used)) => Some(round_usd((total - used).max(0.0))),
        _ => None,
    };
    let key_left = limit_remaining.map(|rem| round_usd(rem.max(0.0)));
    let left = match (account_left, key_left) {
        (Some(acc), Some(cap)) => Some(acc.min(cap)),
        (Some(acc), None) => Some(acc),
        (None, Some(cap)) => Some(cap),
        (None, None) => return Err(missing("nothing about its credits")),
    };
    let spent = if has_limit && key_usage.is_some() {
        key_usage
    } else {
        total_usage.or(key_usage)
    };
    Ok(Usage {
        plan: None,
        pools: Vec::new(),
        credits: Some(Credits {
            left,
            spent,
            spent_month: usage_monthly,
            currency: Some("USD".to_owned()),
            unlimited: false,
            resets: None,
            parts: Vec::new(),
        }),
        banked_resets: None,
    })
}

fn amount(data: &Value, key: &str) -> Option<f64> {
    signed_amount(data, key).filter(|number| *number >= 0.0)
}

fn signed_amount(data: &Value, key: &str) -> Option<f64> {
    data.get(key)
        .and_then(Value::as_f64)
        .filter(|number| number.is_finite())
}

fn round_usd(value: f64) -> f64 {
    (value * 1_000_000.0).round() / 1_000_000.0 + 0.0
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
        let usage = parse(
            br#"{"data":{"usage":8.5,"usage_monthly":3.4,"limit":null,"limit_remaining":null}}{"data":{"total_credits":50.0,"total_usage":12.25}}"#,
        )
        .unwrap();
        let credits = usage.credits.unwrap();
        assert_eq!(credits.left, Some(37.75));
        assert_eq!(credits.spent, Some(12.25));
        assert_eq!(credits.spent_month, Some(3.4));
        assert_eq!(credits.currency.as_deref(), Some("USD"));
        assert!(!credits.unlimited);
        assert_eq!(credits.resets, None);
        assert_eq!(credits.parts, Vec::new());

        let capped = parse(
            br#"{"data":{"usage":4.0,"usage_monthly":1.5,"limit":10.0,"limit_remaining":6.0}}{"data":{"total_credits":50.0,"total_usage":12.25}}"#,
        )
        .unwrap();
        let capped_credits = capped.credits.unwrap();
        assert_eq!(capped_credits.left, Some(6.0));
        assert_eq!(capped_credits.spent, Some(4.0));
        assert_eq!(capped_credits.spent_month, Some(1.5));

        let overdraft = parse(br#"{"data":{"total_credits":10.0,"total_usage":12.5}}"#).unwrap();
        let overdraft_credits = overdraft.credits.unwrap();
        assert_eq!(overdraft_credits.left, Some(0.0));
        assert_eq!(overdraft_credits.spent, Some(12.5));
        assert_eq!(overdraft_credits.spent_month, None);
        assert!(parse(br#"{"data":{"total_credits":"50","total_usage":0}}"#).is_err());
    }

    #[test]
    fn errors_never_repeat_the_key() {
        let error = CallError::Refused("bad header fake-secret-1".into());
        let scrubbed = redact(error, "fake-secret-1").to_string();
        assert!(!scrubbed.contains("fake-secret-1"), "{scrubbed}");
    }
}

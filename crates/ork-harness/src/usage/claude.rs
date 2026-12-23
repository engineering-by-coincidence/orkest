//! Claude Code's subscription usage text.

use serde_json::Value;

use super::{Pool, Usage, Window, dates, json, missing, percent, unasked};
use crate::{CallError, Launcher, Worker};

pub(super) fn ask(launcher: &Launcher, now: u64) -> Result<Usage, CallError> {
    let mut command = launcher.command();
    for variable in Worker::ClaudeCode.account_variables() {
        command.env_remove(variable);
    }
    command.env_remove("ANTHROPIC_BASE_URL").env("TZ", "UTC");
    command.args([
        "-p", "/usage", "--output-format", "json", "--no-session-persistence",
        "--strict-mcp-config", "--mcp-config", r#"{"mcpServers":{}}"#, "--setting-sources", "",
        "--settings", r#"{"disableAllHooks":true}"#,
    ]);
    parse(&json(&mut command, 90, Worker::ClaudeCode)?, now)
}

fn parse(value: &Value, now: u64) -> Result<Usage, CallError> {
    if value.get("is_error").and_then(Value::as_bool) == Some(true) {
        let detail = value
            .get("result")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|detail| !detail.is_empty());
        return Err(detail.map_or_else(|| unasked(Worker::ClaudeCode), missing));
    }
    let text = value
        .get("result")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut usage = Usage::default();
    for (name, window) in text.lines().filter_map(|line| line_window(line, now)) {
        if let Some(pool) = usage.pools.iter_mut().find(|pool| pool.name == name) {
            pool.windows.push(window);
        } else {
            usage.pools.push(Pool {
                name,
                windows: vec![window],
            });
        }
    }
    if usage.pools.is_empty() {
        return Err(unasked(Worker::ClaudeCode));
    }
    Ok(usage)
}

fn line_window(line: &str, now: u64) -> Option<(Option<String>, Window)> {
    let (label, rest) = line.trim().split_once(':')?;
    let (minutes, pool) = if label == "Current session" {
        (300, None)
    } else {
        let scope = label.strip_prefix("Current week")?.trim();
        let name = match scope {
            "" | "(all models)" => None,
            _ => Some(scope.strip_prefix('(')?.strip_suffix(')')?.to_owned()),
        };
        (10080, name)
    };
    let (used, _) = rest.trim().split_once("% used")?;
    let used: f64 = used.parse().ok()?;
    let left = percent(100.0 - used)?;
    let resets = rest
        .split_once("resets ")
        .and_then(|(_, date)| dates::claude(date, now));
    Some((
        pool,
        Window {
            name: super::window_name(Some(minutes)),
            minutes: Some(minutes),
            left,
            resets,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::{line_window, parse};
    use serde_json::json;

    #[test]
    fn reset_and_elapsed_time_are_optional() {
        let (_, window) = line_window("Current session: 23.5% used", 0).unwrap();
        assert_eq!(window.left, 76.5);
        assert_eq!(window.resets, None);
        assert_eq!(window.minutes, Some(300));
        let (pool, window) = line_window(
            "Current week (Opus): 7% used · resets Jan 2 at 9pm (UTC)",
            0,
        )
        .unwrap();
        assert_eq!(pool.as_deref(), Some("Opus"));
        assert_eq!(window.resets, Some(162_000));
        assert!(line_window("Current session: NaN% used", 0).is_none());
    }

    #[test]
    fn all_models_share_one_pool_and_costs_are_not_usage() {
        let text = "Current session: 20% used\nCurrent week (all models): 30% used\nCurrent week (Opus): 10% used";
        let usage = parse(&json!({"result": text}), 0).unwrap();
        assert_eq!(usage.pools.len(), 2);
        assert_eq!(usage.pools[0].windows.len(), 2);
        assert!(parse(&json!({"result": "Estimated cost: $0.00"}), 0).is_err());
    }

    #[test]
    fn over_limit_and_negative_percentages_clamp_while_non_numbers_are_dropped() {
        let (_, over) = line_window("Current session: 124% used", 0).unwrap();
        assert_eq!(over.left, 0.0);
        let (_, under) = line_window("Current week (all models): -5% used", 0).unwrap();
        assert_eq!(under.left, 100.0);
        assert!(line_window("Current session: inf% used", 0).is_none());
        assert!(line_window("Current session: many% used", 0).is_none());
    }
}

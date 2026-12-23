//! Antigravity's named groups of shared quota windows.

use serde_json::Value;

use super::{Pool, Usage, Window, dates, json, missing, text};
use crate::{CallError, Launcher};

pub(super) fn ask(launcher: &Launcher) -> Result<Usage, CallError> {
    let mut command = launcher.command();
    command.args(["-p", "/usage", "--output-format", "json"]);
    parse(&json(&mut command, 60)?)
}

fn parse(value: &Value) -> Result<Usage, CallError> {
    if value
        .get("status")
        .and_then(Value::as_str)
        .is_some_and(|status| status != "SUCCESS")
    {
        return Err(missing("usage request failed"));
    }
    let groups = value
        .pointer("/command/data/groups")
        .and_then(Value::as_array);
    let mut pools = Vec::new();
    for group in groups.into_iter().flatten() {
        let buckets = group.get("buckets").and_then(Value::as_array);
        let windows: Vec<_> = buckets.into_iter().flatten().filter_map(window).collect();
        if !windows.is_empty() {
            pools.push(Pool {
                name: text(group, "name"),
                windows,
            });
        }
    }
    if pools.is_empty() {
        return Err(missing("no quota windows"));
    }
    Ok(Usage {
        pools,
        ..Usage::default()
    })
}

fn window(bucket: &Value) -> Option<Window> {
    if bucket.get("disabled").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let left = bucket.get("remaining_fraction")?.as_f64()?;
    if !(0.0..=1.0).contains(&left) {
        return None;
    }
    let name = text(bucket, "window")?;
    let minutes = match name.as_str() {
        "5h" => Some(300),
        "weekly" => Some(10080),
        _ => None,
    };
    Some(Window {
        name,
        minutes,
        left: left * 100.0,
        resets: bucket
            .get("reset_time")
            .and_then(Value::as_str)
            .and_then(dates::iso),
    })
}

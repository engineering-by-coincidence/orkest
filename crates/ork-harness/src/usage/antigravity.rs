//! Antigravity's named groups of shared quota windows.

use serde_json::Value;

use super::{Pool, Usage, Window, dates, json, percent, text, unasked};
use crate::{CallError, Launcher, Worker};

pub(super) fn ask(launcher: &Launcher) -> Result<Usage, CallError> {
    let mut command = launcher.command();
    command.args(["-p", "/usage", "--output-format", "json"]);
    parse(&json(&mut command, 60, Worker::Antigravity)?)
}

fn parse(value: &Value) -> Result<Usage, CallError> {
    if value
        .get("status")
        .and_then(Value::as_str)
        .is_some_and(|status| status != "SUCCESS")
    {
        let detail = text(value, "error")
            .or_else(|| text(value, "response"))
            .map(|detail| detail.trim().to_owned())
            .filter(|detail| !detail.is_empty());
        return Err(detail.map_or_else(|| unasked(Worker::Antigravity), CallError::Refused));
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
        return Err(unasked(Worker::Antigravity));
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
    let left = percent(left * 100.0)?;
    let name = text(bucket, "window")?;
    let minutes = match name.as_str() {
        "5h" => Some(300),
        "weekly" => Some(10080),
        _ => None,
    };
    Some(Window {
        name,
        minutes,
        left,
        resets: bucket
            .get("reset_time")
            .and_then(Value::as_str)
            .and_then(dates::iso),
    })
}

#[cfg(test)]
mod tests {
    use super::parse;
    use serde_json::json;

    #[test]
    fn out_of_range_fractions_clamp_and_round_to_tenths() {
        let usage = parse(&json!({
            "status": "SUCCESS",
            "command": {"data": {"groups": [{
                "name": "Group Blue",
                "buckets": [
                    {"window": "weekly", "remaining_fraction": -0.15},
                    {"window": "5h", "remaining_fraction": 0.1844},
                    {"window": "5h", "remaining_fraction": 1.25},
                    {"window": "5h", "remaining_fraction": "none"}
                ]
            }]}}
        }))
        .unwrap();
        let windows = &usage.pools[0].windows;
        assert_eq!(windows.len(), 3);
        assert_eq!(windows[0].left, 0.0);
        assert_eq!(windows[1].left, 18.4);
        assert_eq!(windows[2].left, 100.0);
    }
}

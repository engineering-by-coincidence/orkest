//! Codex's app-server allowance response.

use std::time::Duration;

use serde_json::{Value, json};

use super::{Credits, Pool, Usage, Window, missing, text, window_name};
use crate::app_server::AppServer;
use crate::{CallError, Launcher};

pub(super) fn ask(launcher: &Launcher) -> Result<Usage, CallError> {
    let mut command = launcher.command();
    command.env("ORK_RUN", "quota").current_dir("/");
    let mut server = AppServer::start_with(&mut command, Duration::from_secs(30))?;
    parse(&server.ask("account/rateLimits/read", &json!({}))?)
}

fn parse(value: &Value) -> Result<Usage, CallError> {
    let mut usage = Usage::default();
    if let Some(limits) = value.get("rateLimitsByLimitId").and_then(Value::as_object) {
        for (id, limit) in limits {
            add(&mut usage, id, limit);
        }
    } else if let Some(limit) = value.get("rateLimits").filter(|limit| limit.is_object()) {
        let id = limit
            .get("limitId")
            .and_then(Value::as_str)
            .unwrap_or("codex");
        add(&mut usage, id, limit);
    }
    if usage.pools.is_empty() && usage.credits.is_none() {
        return Err(missing(
            "no rate limits or credits; account may not be signed in",
        ));
    }
    Ok(usage)
}

fn add(usage: &mut Usage, id: &str, limit: &Value) {
    if usage.plan.is_none() || id == "codex" {
        usage.plan = text(limit, "planType");
    }
    let windows: Vec<_> = ["primary", "secondary"]
        .into_iter()
        .filter_map(|key| window(limit.get(key)?))
        .collect();
    if !windows.is_empty() {
        let name =
            (id != "codex").then(|| text(limit, "limitName").unwrap_or_else(|| id.to_owned()));
        usage.pools.push(Pool { name, windows });
    }
    if id == "codex" {
        usage.credits = limit
            .get("credits")
            .filter(|it| it.is_object())
            .map(|credits| {
                let unlimited = credits.get("unlimited").and_then(Value::as_bool) == Some(true);
                let balance = text(credits, "balance")
                    .and_then(|text| text.parse::<f64>().ok())
                    .filter(|balance| balance.is_finite() && *balance >= 0.0);
                let left = match (
                    unlimited,
                    credits.get("hasCredits").and_then(Value::as_bool),
                ) {
                    (true, _) => None,
                    (false, Some(false)) => Some(0.0),
                    _ => balance,
                };
                Credits {
                    left,
                    unlimited,
                    resets: None,
                }
            });
    }
}

fn window(value: &Value) -> Option<Window> {
    let used = value.get("usedPercent")?.as_f64()?;
    if !(0.0..=100.0).contains(&used) {
        return None;
    }
    let minutes = value
        .get("windowDurationMins")
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .filter(|minutes| *minutes > 0);
    Some(Window {
        name: window_name(minutes),
        minutes,
        left: 100.0 - used,
        resets: value.get("resetsAt").and_then(Value::as_u64),
    })
}

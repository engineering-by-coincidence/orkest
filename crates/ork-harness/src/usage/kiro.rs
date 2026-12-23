//! Kiro's read-only ACP account endpoint.

use std::fs::{self, DirBuilder};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use super::{CreditPart, Credits, Usage, dates, text, unasked};
use crate::app_server::AppServer;
use crate::{CallError, Launcher, Worker};

pub(super) fn ask(launcher: &Launcher, temporary: &Path, now: u64) -> Result<Usage, CallError> {
    let directory = Empty::new(temporary).map_err(CallError::Broken)?;
    let mut command = launcher.command();
    command
        .args(["acp", "--agent-engine=v3", "--workspace-trust=untrusted"])
        .current_dir(&directory.0)
        .env("KIRO_AGENT_CONFIG_DIR", &directory.0)
        .env_remove("OPENROUTER_API_KEY")
        .env("ORK_RUN", "quota");
    let mut server = AppServer::connect(&mut command, Duration::from_secs(15), true)?;
    server.ask(
        "initialize",
        &json!({
            "protocolVersion": 1, "clientCapabilities": {},
            "clientInfo": {"name": "ork", "version": env!("CARGO_PKG_VERSION")},
        }),
    )?;
    parse(&server.ask("_kiro/account/getUsage", &json!({}))?, now)
}

enum Expiry {
    Active(Option<u64>),
    Expired,
}

fn parse(value: &Value, now: u64) -> Result<Usage, CallError> {
    if value.get("success").and_then(Value::as_bool) != Some(true) {
        return Err(unasked(Worker::Kiro));
    }
    let data = value.get("data").ok_or_else(|| unasked(Worker::Kiro))?;
    let credit = data
        .get("usageBreakdowns")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|entry| entry.get("resourceType").and_then(Value::as_str) == Some("CREDIT"))
        .ok_or_else(|| unasked(Worker::Kiro))?;
    let unlimited = credit.get("hasLimit").and_then(Value::as_bool) == Some(false);
    let mut parts = Vec::new();
    let mut left = if unlimited {
        0.0
    } else {
        let plan_left = round_amount(remaining(credit, "limit")?);
        parts.push(CreditPart {
            name: "Monthly plan".to_owned(),
            left: plan_left,
            expires: None,
        });
        plan_left
    };
    for key in ["bonusCredits", "addOnCredits"] {
        for entry in data
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Expiry::Active(expires) = part_expiry(entry, now) else {
                continue;
            };
            let part_left = round_amount(remaining(entry, "total")?);
            left = round_amount(left + part_left);
            parts.push(CreditPart {
                name: part_name(entry),
                left: part_left,
                expires,
            });
        }
    }
    parts.sort_by_key(|part| part.expires.unwrap_or(u64::MAX));
    Ok(Usage {
        plan: text(data, "planName"),
        pools: Vec::new(),
        credits: Some(Credits {
            left: (!unlimited).then_some(left),
            spent: None,
            spent_month: None,
            currency: None,
            unlimited,
            resets: data
                .get("billingCycleReset")
                .and_then(Value::as_str)
                .and_then(dates::iso),
            parts,
        }),
        banked_resets: None,
    })
}

fn part_name(entry: &Value) -> String {
    text(entry, "name")
        .or_else(|| text(entry, "displayName"))
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Additional credits".to_owned())
}

fn part_expiry(entry: &Value, now: u64) -> Expiry {
    let raw_days = entry.get("daysUntilExpiry").and_then(Value::as_f64);
    if raw_days.is_some_and(|days| days < 0.0) {
        return Expiry::Expired;
    }
    let days = raw_days.filter(|days| days.is_finite());
    if let Some(raw) = entry
        .get("expiresAt")
        .or_else(|| entry.get("expiryDate"))
        .and_then(Value::as_str)
        && let Some(parsed) = dates::iso(raw)
    {
        let stamp = if raw.contains('T') {
            parsed
        } else {
            parsed.saturating_add(86_399)
        };
        if days.is_none() && stamp < now {
            return Expiry::Expired;
        }
        return Expiry::Active(Some(stamp));
    }
    let Some(days) = days else {
        return Expiry::Active(None);
    };
    let Ok(whole) = Duration::try_from_secs_f64(days.floor()) else {
        return Expiry::Active(None);
    };
    let end_of_today = (now / 86_400 + 1).saturating_mul(86_400).saturating_sub(1);
    Expiry::Active(Some(
        end_of_today.saturating_add(whole.as_secs().saturating_mul(86_400)),
    ))
}

fn round_amount(value: f64) -> f64 {
    (value * 1_000_000.0).round() / 1_000_000.0 + 0.0
}

fn remaining(entry: &Value, total: &str) -> Result<f64, CallError> {
    let number = |key| {
        entry
            .get(key)
            .and_then(Value::as_f64)
            .filter(|number| number.is_finite() && *number >= 0.0)
    };
    let total = number(total).ok_or_else(|| unasked(Worker::Kiro))?;
    let used = number("used").ok_or_else(|| unasked(Worker::Kiro))?;
    Ok((total - used).max(0.0))
}

struct Empty(PathBuf);

impl Empty {
    fn new(temporary: &Path) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let name = format!(
                "ork-quota-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let path = temporary.join(name);
            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(Self(fs::canonicalize(&path).unwrap_or(path))),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
    }
}

impl Drop for Empty {
    fn drop(&mut self) {
        // Leave any files the CLI wrote for inspection; only an empty directory is removed.
        let _ = fs::remove_dir(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::parse;
    use serde_json::json;

    #[test]
    fn balance_parts_sort_by_expiry_keep_zero_balances_and_sum_into_left() {
        let now = 1_798_050_000_u64;
        let usage = parse(
            &json!({
                "success": true,
                "data": {
                    "planName": "Pro",
                    "billingCycleReset": "2027-01-01",
                    "usageBreakdowns": [{"resourceType": "CREDIT", "hasLimit": true, "limit": 100.0, "used": 20.0}],
                    "bonusCredits": [
                        {"name": "Festive grant", "total": 10000.0, "used": 0.36, "daysUntilExpiry": 39},
                        {"name": "Starter trial", "total": 50.0, "used": 50.0, "daysUntilExpiry": 5},
                        {"name": "Old bonus", "total": 300.0, "used": 0.0, "daysUntilExpiry": -1}
                    ],
                    "addOnCredits": [
                        {"name": "Extra pack", "total": 25.0, "used": 12.66},
                        {"total": 10.0, "used": 2.5, "expiresAt": "2027-01-10T12:00:00Z"}
                    ]
                }
            }),
            now,
        )
        .unwrap();
        let credits = usage.credits.unwrap();
        assert_eq!(credits.left, Some(10099.48));
        assert_eq!(credits.spent, None);
        assert_eq!(credits.spent_month, None);
        let names: Vec<_> = credits.parts.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Starter trial", "Additional credits", "Festive grant", "Monthly plan",
                "Extra pack",
            ]
        );
        assert_eq!(credits.parts[0].left, 0.0);
        assert_eq!(credits.parts[1].expires, Some(1_799_582_400));
        assert_eq!((credits.parts[2].expires.unwrap() - now) / 86_400, 39);
        assert_eq!(credits.parts[3].expires, None);
        assert_eq!(credits.parts[4].expires, None);
    }
}

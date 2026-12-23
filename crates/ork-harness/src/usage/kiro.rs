//! Kiro's read-only ACP account endpoint.

use std::fs::{self, DirBuilder};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use super::{Credits, Usage, dates, missing, text};
use crate::app_server::AppServer;
use crate::{CallError, Launcher};

pub(super) fn ask(launcher: &Launcher, temporary: &Path) -> Result<Usage, CallError> {
    let directory = Empty::new(temporary).map_err(CallError::Broken)?;
    let mut command = launcher.command();
    command
        .args(["acp", "--agent-engine=v3", "--workspace-trust=untrusted"])
        .current_dir(&directory.0)
        .env("KIRO_AGENT_CONFIG_DIR", &directory.0)
        .env("ORK_RUN", "quota");
    let mut server = AppServer::connect(&mut command, Duration::from_secs(15), true)?;
    server.ask(
        "initialize",
        &json!({
            "protocolVersion": 1, "clientCapabilities": {},
            "clientInfo": {"name": "ork", "version": env!("CARGO_PKG_VERSION")},
        }),
    )?;
    parse(&server.ask("_kiro/account/getUsage", &json!({}))?)
}

fn parse(value: &Value) -> Result<Usage, CallError> {
    if value.get("success").and_then(Value::as_bool) != Some(true) {
        return Err(missing("usage unavailable; account may not be signed in"));
    }
    let data = value.get("data").ok_or_else(|| missing("no usage data"))?;
    let credit = data
        .get("usageBreakdowns")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|entry| entry.get("resourceType").and_then(Value::as_str) == Some("CREDIT"))
        .ok_or_else(|| missing("no credit allowance"))?;
    let unlimited = credit.get("hasLimit").and_then(Value::as_bool) == Some(false);
    let mut left = if unlimited {
        0.0
    } else {
        remaining(credit, "limit")?
    };
    for key in ["bonusCredits", "addOnCredits"] {
        for entry in data
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if entry
                .get("daysUntilExpiry")
                .and_then(Value::as_f64)
                .is_some_and(|days| days < 0.0)
            {
                continue;
            }
            left += remaining(entry, "total")?;
        }
    }
    Ok(Usage {
        plan: text(data, "planName"),
        pools: Vec::new(),
        credits: Some(Credits {
            left: (!unlimited).then_some(left),
            unlimited,
            resets: data
                .get("billingCycleReset")
                .and_then(Value::as_str)
                .and_then(dates::iso),
        }),
    })
}

fn remaining(entry: &Value, total: &str) -> Result<f64, CallError> {
    let number = |key| {
        entry
            .get(key)
            .and_then(Value::as_f64)
            .filter(|number| *number >= 0.0)
    };
    let total = number(total).ok_or_else(|| missing("incomplete credit breakdown"))?;
    let used = number("used").ok_or_else(|| missing("incomplete credit breakdown"))?;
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

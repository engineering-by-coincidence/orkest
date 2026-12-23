//! ork quota: saved allowances, refreshed only when they are due.

use std::fmt;

use ork_harness::{Launcher, Worker, usage};
use ork_quota::{Account, Mode, Quota, Reading};
use serde::Serialize;

use crate::age::{age, until};
use crate::commands::home;
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::output;
use crate::table::Table;

#[derive(Serialize)]
pub(crate) struct Report {
    #[serde(flatten)]
    readings: ork_quota::Report,
    #[serde(skip)]
    now: u64,
}

pub(crate) fn run(refresh: bool, cached: bool, environment: &Environment) -> Result<Report, Error> {
    let installed = accounts(environment);
    let accounts: Vec<_> = installed
        .iter()
        .map(|(account, _)| account.clone())
        .collect();
    let mode = if cached {
        Mode::Cached
    } else if refresh {
        Mode::Refresh
    } else {
        Mode::Due
    };
    let ask = |account: &Account| {
        let launcher = installed
            .iter()
            .find(|(it, _)| it.harness == account.harness && it.account == account.account)
            .map(|(_, launcher)| launcher)
            .ok_or_else(|| "account disappeared".to_owned())?;
        launcher
            .worker
            .usage(
                launcher,
                environment::now().as_secs(),
                &environment.temporary,
            )
            .map_err(|error| error.to_string())
    };
    let readings = Quota::new(home(environment)?.root()).read(
        &accounts,
        mode,
        || environment::now().as_secs(),
        ask,
    );
    if let Some(problem) = &readings.problem {
        output::note(problem);
    }
    Ok(Report {
        readings,
        now: environment::now().as_secs(),
    })
}

fn accounts(environment: &Environment) -> Vec<(Account, Launcher)> {
    let mut installed = Vec::new();
    for worker in Worker::ALL
        .into_iter()
        .filter(|worker| *worker != Worker::OpenCode)
    {
        let Some(launcher) = environment.launcher(worker) else {
            continue;
        };
        if worker == Worker::ClaudeCode {
            installed.extend(claude_accounts(environment, &launcher));
        } else {
            let name = match worker {
                Worker::Codex => "Codex",
                Worker::Antigravity => "Antigravity",
                _ => "Kiro",
            };
            let account = Account {
                harness: worker.name().to_owned(),
                account: environment.account(&launcher),
                name: name.to_owned(),
            };
            installed.push((account, launcher));
        }
    }
    installed
}

fn claude_accounts(environment: &Environment, base: &Launcher) -> Vec<(Account, Launcher)> {
    let worker = Worker::ClaudeCode;
    let mut installed = Vec::new();
    for home in usage::claude_homes(&environment.places()) {
        let usual = environment
            .user_home
            .as_ref()
            .map(|home| home.join(".claude"));
        let name = home
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let suffix = name.strip_prefix(".claude-").unwrap_or(name);
        let name = if usual.as_ref() == Some(&home) {
            "Claude Code".to_owned()
        } else {
            format!("Claude Code {suffix}")
        };
        let account = Account {
            harness: worker.name().to_owned(),
            account: home.display().to_string(),
            name,
        };
        let launcher = Launcher {
            worker,
            program: base.program.clone(),
            without: base.without.clone(),
            home: (usual.as_ref() != Some(&home)).then_some(home),
        };
        installed.push((account, launcher));
    }
    installed
}

impl fmt::Display for Report {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.readings.accounts.is_empty() {
            return write!(formatter, "no accounts");
        }
        let rows = self
            .readings
            .accounts
            .iter()
            .flat_map(|account| rows(account, self.now))
            .collect();
        Table(rows).fmt(formatter)
    }
}

fn rows(reading: &Reading, now: u64) -> Vec<[String; 5]> {
    let name = &reading.account.name;
    let mut rows = Vec::new();
    for pool in &reading.pools {
        for window in &pool.windows {
            let allowance = &window.allowance;
            let label = pool.name.as_ref().map_or_else(
                || allowance.name.clone(),
                |pool| format!("{pool} {}", allowance.name),
            );
            rows.push([
                name.clone(),
                label,
                format!("{:.1}% left", allowance.left),
                reset(allowance.resets, now),
                words(window.pace),
            ]);
        }
    }
    if let Some(credits) = &reading.credits {
        let left = if credits.unlimited {
            "unlimited".to_owned()
        } else {
            credits
                .left
                .map_or_else(|| "unknown".to_owned(), |left| format!("{left:.2} left"))
        };
        rows.push([
            name.clone(),
            "credits".to_owned(),
            left,
            reset(credits.resets, now),
            String::new(),
        ]);
    }
    if let Some(problem) = &reading.problem {
        let old = reading.read.map_or_else(
            || "no reading".to_owned(),
            |read| format!("numbers {} old", age(now.saturating_sub(read))),
        );
        rows.push([
            name.clone(),
            problem.clone(),
            old,
            String::new(),
            String::new(),
        ]);
    }
    rows
}

fn reset(time: Option<u64>, now: u64) -> String {
    time.map_or_else(
        || "unknown reset".to_owned(),
        |time| {
            if time <= now {
                "reset due".to_owned()
            } else {
                format!("in {}", until(time - now))
            }
        },
    )
}

fn words(pace: Option<f64>) -> String {
    match pace {
        Some(pace) if pace >= 10.0 => format!("{pace:.0} points above even use"),
        Some(pace) if pace <= -10.0 => format!("{:.0} points below even use", -pace),
        _ => String::new(),
    }
}

//! ork quota: saved allowances, refreshed only when they are due.

use std::fmt;
use std::path::{Path, PathBuf};

use ork_harness::usage::{self, Credits, Usage};
use ork_harness::{Harness, Launcher, Worker};
use ork_home::Home;
use ork_quota::{Account, ForModel, Mode, PaceNote, Quota, Reading, Window};
use ork_sessions::{Session, Sessions};
use rustix::process::setsid;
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

enum Probe {
    Cli(Launcher),
    OpenRouter { curl: Option<PathBuf>, key: String },
}

pub(crate) fn run(refresh: bool, cached: bool, environment: &Environment) -> Result<Report, Error> {
    let installed = accounts(environment);
    let listed: Vec<_> = installed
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
    let ask = |a: &Account| {
        let same = |(it, _): &&(Account, Probe)| {
            (&it.harness, &it.account, &it.key_hash) == (&a.harness, &a.account, &a.key_hash)
        };
        let probe = installed.iter().find(same).map(|(_, p)| p);
        ask_probe(
            probe.ok_or_else(|| "account disappeared".to_owned())?,
            environment,
        )
    };
    let readings = Quota::new(home(environment)?.root()).read(
        &listed,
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

/// Reads the single account that a worker run will use, refreshing it only when it is due.
pub(crate) fn reading_for(
    worker: Worker,
    launcher: &Launcher,
    account_id: &str,
    home: &Home,
    environment: &Environment,
) -> Option<Reading> {
    let (account, probe) = single_account(worker, launcher, account_id, environment)?;
    Some(Quota::new(home.root()).read_one(
        &account,
        || environment::now().as_secs(),
        |_| ask_cli(&probe, environment),
    ))
}

/// True when `(harness, account)` is an installed quota-bearing account on this machine.
pub(crate) fn can_probe(harness: &str, account: &str, environment: &Environment) -> bool {
    session_probe(harness, account, environment).is_some()
}

/// The only quota data Herdr carries between machines.
pub(crate) fn windows(home: &Home, session: &Session) -> Option<ForModel> {
    Quota::new(home.root()).cached_for_model(
        &session.harness,
        &session.account,
        session.model.as_deref(),
    )
}

/// A remote pane reads the same slice as the label. Only a detached hook refreshes an account.
pub(crate) fn for_session(
    harness: Harness,
    session_id: &str,
    label: bool,
    environment: &Environment,
) -> Result<(), Error> {
    if !label {
        let _ = setsid();
    }
    let home = home(environment)?;
    let sessions = Sessions::new(home.root());
    let now = environment::now().as_secs();
    let found = sessions
        .get(harness.name(), session_id, now)
        .filter(|it| it.id == session_id && it.harness == harness.name());
    if label {
        return output::line(&found.and_then(|session| windows(&home, &session)));
    }
    let Some(session) = found else { return Ok(()) };
    let Some((account, probe)) = session_probe(&session.harness, &session.account, environment)
    else {
        return Ok(());
    };
    let ran = Quota::new(home.root()).refresh_one(
        &account,
        || environment::now().as_secs(),
        |_| ask_cli(&probe, environment),
    );
    if ran {
        crate::herdr::renew_quotas(&home, &sessions, &session, None, environment);
    }
    Ok(())
}

fn single_account(
    worker: Worker,
    base: &Launcher,
    account_id: &str,
    environment: &Environment,
) -> Option<(Account, Launcher)> {
    if worker == Worker::OpenCode || worker.account_variables().contains(&account_id) {
        return None;
    }
    let (name, probe_home) = if worker == Worker::ClaudeCode {
        let path = PathBuf::from(account_id);
        let usual = environment
            .user_home
            .as_ref()
            .map(|user| user.join(".claude"));
        let name = claude_name(&path, usual.as_deref());
        (name, (usual.as_ref() != Some(&path)).then_some(path))
    } else {
        (worker_label(worker).to_owned(), base.home.clone())
    };
    let account = Account {
        harness: worker.name().to_owned(),
        account: account_id.to_owned(),
        name,
        key_hash: None,
    };
    let probe = Launcher {
        worker,
        program: base.program.clone(),
        without: base.without.clone(),
        home: probe_home,
    };
    Some((account, probe))
}

fn session_probe(
    harness: &str,
    account_id: &str,
    environment: &Environment,
) -> Option<(Account, Launcher)> {
    let worker = Worker::from_name(harness)?;
    if worker == Worker::ClaudeCode
        && !usage::claude_homes(&environment.places())
            .iter()
            .any(|home| home == Path::new(account_id))
    {
        return None;
    }
    let launcher = environment.launcher(worker)?;
    single_account(worker, &launcher, account_id, environment)
}

fn ask_cli(launcher: &Launcher, environment: &Environment) -> Result<Usage, String> {
    launcher
        .worker
        .usage(
            launcher,
            environment::now().as_secs(),
            &environment.temporary,
        )
        .map_err(|error| error.to_string())
}

fn ask_probe(probe: &Probe, environment: &Environment) -> Result<Usage, String> {
    match probe {
        Probe::Cli(launcher) => ask_cli(launcher, environment),
        Probe::OpenRouter {
            curl: Some(curl),
            key,
        } => usage::openrouter(curl, environment.session_variables(), key)
            .map_err(|error| error.to_string()),
        Probe::OpenRouter { curl: None, .. } => Err("not on your PATH: curl".to_owned()),
    }
}

fn accounts(environment: &Environment) -> Vec<(Account, Probe)> {
    let mut installed = Vec::new();
    for worker in Worker::ALL {
        if worker == Worker::OpenCode {
            if let Some(key) = environment.openrouter_key() {
                let account = Account {
                    harness: worker.name().to_owned(),
                    account: environment.worker_account(worker),
                    name: "OpenRouter".to_owned(),
                    key_hash: Some(ork_quota::key_hash(&key)),
                };
                let curl = environment.find("curl");
                installed.push((account, Probe::OpenRouter { curl, key }));
            }
            continue;
        }
        let Some(launcher) = environment.launcher(worker) else {
            continue;
        };
        if worker == Worker::ClaudeCode {
            installed.extend(claude_accounts(environment, &launcher));
        } else {
            let account = Account {
                harness: worker.name().to_owned(),
                account: environment.account(&launcher),
                name: worker_label(worker).to_owned(),
                key_hash: None,
            };
            installed.push((account, Probe::Cli(launcher)));
        }
    }
    installed
}

fn worker_label(worker: Worker) -> &'static str {
    match worker {
        Worker::Codex => "Codex",
        Worker::Antigravity => "Antigravity",
        _ => "Kiro",
    }
}

fn claude_name(home: &Path, usual: Option<&Path>) -> String {
    if usual == Some(home) {
        return "Claude Code".to_owned();
    }
    let name = home
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let suffix = name.strip_prefix(".claude-").unwrap_or(name);
    format!("Claude Code {suffix}")
}

fn claude_accounts(environment: &Environment, base: &Launcher) -> Vec<(Account, Probe)> {
    usage::claude_homes(&environment.places())
        .into_iter()
        .filter_map(|home| {
            let id = home.display().to_string();
            let (account, probe) = single_account(Worker::ClaudeCode, base, &id, environment)?;
            Some((account, Probe::Cli(probe)))
        })
        .collect()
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

fn rows(reading: &Reading, now: u64) -> Vec<[String; 6]> {
    let name = &reading.account.name;
    let mut rows = Vec::new();
    for pool in &reading.pools {
        for window in &pool.windows {
            rows.push(window_row(
                name,
                pool.name.as_deref(),
                window,
                reading.read,
                now,
            ));
        }
    }
    if let Some(credits) = &reading.credits {
        credit_rows(name, credits, now, &mut rows);
    }
    if let Some(count) = reading.banked_resets.filter(|count| *count > 0) {
        let noun = if count == 1 {
            "banked reset"
        } else {
            "banked resets"
        };
        rows.push([
            name.clone(),
            format!("{count} {noun}"),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ]);
    }
    if let Some(problem) = &reading.problem {
        rows.push([
            name.clone(),
            problem.clone(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ]);
    }
    if let Some(read) = reading.read {
        let elapsed = now.saturating_sub(read);
        if elapsed >= 60
            && let Some([.., age_cell]) = rows.first_mut()
        {
            *age_cell = format!("{} ago", age(elapsed));
        }
    }
    rows
}

fn window_row(
    account: &str,
    pool: Option<&str>,
    window: &Window,
    read: Option<u64>,
    now: u64,
) -> [String; 6] {
    let allowance = &window.allowance;
    let label = pool.map_or_else(
        || allowance.name.clone(),
        |pool| format!("{pool} {}", allowance.name),
    );
    let (left, note) = if allowance.left <= 0.0 {
        ("used up".to_owned(), String::new())
    } else {
        (
            format!("{:.0}% left", allowance.left),
            words(window, read, now),
        )
    };
    [
        account.to_owned(),
        label,
        left,
        reset(allowance.resets, now),
        note,
        String::new(),
    ]
}

fn credit_rows(account: &str, credits: &Credits, now: u64, rows: &mut Vec<[String; 6]>) {
    let currency = credits.currency.as_deref();
    let spent = credits.spent_month.map_or_else(String::new, |amount| {
        format!("{} spent this month", credit_amount(amount, currency))
    });
    rows.push([
        account.to_owned(),
        "credits".to_owned(),
        credit_left(credits),
        reset(credits.resets, now),
        spent,
        String::new(),
    ]);
    for part in &credits.parts {
        if part.left > 0.0 {
            rows.push([
                account.to_owned(),
                part.name.clone(),
                format!("{} left", credit_amount(part.left, currency)),
                expires(part.expires, now),
                String::new(),
                String::new(),
            ]);
        }
    }
}

fn credit_amount(amount: f64, currency: Option<&str>) -> String {
    match currency {
        Some("USD") => format!("${amount:.2}"),
        Some(currency) => format!("{amount:.2} {currency}"),
        None => format!("{amount:.2}"),
    }
}

fn credit_left(credits: &Credits) -> String {
    if credits.unlimited {
        return "unlimited".to_owned();
    }
    let Some(left) = credits.left else {
        return "unknown".to_owned();
    };
    format!("{} left", credit_amount(left, credits.currency.as_deref()))
}

fn expires(time: Option<u64>, now: u64) -> String {
    time.map_or_else(String::new, |time| {
        if time <= now {
            "expired".to_owned()
        } else {
            format!("expires in {}", age(time - now))
        }
    })
}

fn reset(time: Option<u64>, now: u64) -> String {
    time.map_or_else(String::new, |time| {
        if time <= now {
            "reset due".to_owned()
        } else {
            format!("in {}", until(time - now))
        }
    })
}

fn words(window: &Window, read: Option<u64>, now: u64) -> String {
    match window.pace_note(read, now) {
        Some(PaceNote::RunsOutEarly) => "runs out early at this pace".to_owned(),
        Some(PaceNote::ExpiresUnused(percent)) => format!("{percent}% will expire unused"),
        None => String::new(),
    }
}

//! Bridges sessions, cached quota readings, and workers to Herdr terminal labels.

use std::collections::BTreeMap;
use std::process::{Command, Stdio};

use ork_delegation::Record;
use ork_herdr::{SessionLabels, WorkerTerminal};
use ork_home::Home;
use ork_quota::Quota;
use ork_sessions::{Session, Sessions, State, caption};

use crate::commands::quota;
use crate::environment::{self, Environment};

/// Updates a session's Herdr labels from a hook, and starts a background quota refresh if due.
pub(crate) fn sync_from_hook(
    home: &Home,
    sessions: &Sessions,
    harness: &str,
    id: &str,
    environment: &Environment,
) {
    if environment.is_worker || environment.herdr.is_none() {
        return;
    }
    let now = environment::now().as_secs();
    let Some(session) = sessions.get(harness, id, now) else {
        return;
    };
    if write_labels(home, sessions, &session, environment) {
        maybe_refresh_quota(home, &session, environment);
    }
}

/// Checks whether a working session in Herdr needs a background quota refresh when its file on disk
/// did not change on this step.
pub(crate) fn refresh_if_due(
    home: &Home,
    sessions: &Sessions,
    harness: &str,
    id: &str,
    environment: &Environment,
) {
    if environment.is_worker || environment.herdr.is_none() {
        return;
    }
    let now = environment::now().as_secs();
    if !Quota::new(home.root()).needs_background_refresh(
        harness,
        &session_account(sessions, harness, id, now),
        now,
    ) {
        return;
    }
    if let Some(session) = sessions.get(harness, id, now) {
        maybe_refresh_quota(home, &session, environment);
    }
}

/// Updates a session's Herdr labels without spawning a background quota probe.
pub(crate) fn renew_label(
    home: &Home,
    sessions: &Sessions,
    session: &Session,
    environment: &Environment,
) {
    if environment.is_worker {
        return;
    }
    let _ = write_labels(home, sessions, session, environment);
}

/// Removes a session's labels from Herdr when the session ends.
pub(crate) fn clear(environment: &Environment, id: &str) {
    if environment.is_worker {
        return;
    }
    if let Some(context) = &environment.herdr {
        ork_herdr::clear(context, id);
    }
}

/// Opens a child terminal in Herdr following `record`, ignoring any failure.
pub(crate) fn spawn_worker(
    home: &Home,
    record: &Record,
    caller: Option<&Session>,
    task: &str,
    environment: &Environment,
) {
    if environment.is_worker {
        return;
    }
    let (Some(context), Some(executable)) = (&environment.herdr, &environment.executable) else {
        return;
    };
    let argv = vec![
        executable.to_string_lossy().into_owned(),
        "run".to_owned(),
        "follow".to_owned(),
        record.id.to_string(),
    ];
    let env = BTreeMap::from([(
        ork_home::VARIABLE.to_owned(),
        home.root().to_string_lossy().into_owned(),
    )]);
    let focus = caption(task);
    let worker = WorkerTerminal {
        run: record.id,
        harness: &record.order.harness,
        model: &record.order.model,
        effort: record.order.effort.as_deref(),
        focus: &focus,
        directory: &record.order.directory,
        argv: &argv,
        env,
    };
    ork_herdr::spawn_worker(context, caller.map(|own| own.id.as_str()), &worker);
}

fn write_labels(
    home: &Home,
    sessions: &Sessions,
    session: &Session,
    environment: &Environment,
) -> bool {
    let Some(context) = &environment.herdr else {
        return false;
    };
    let quota = Quota::new(home.root())
        .cached_for_model(&session.harness, &session.account, session.model.as_deref())
        .and_then(|slice| serde_json::to_string(&slice).ok());
    let now = environment::now().as_secs();
    let open = sessions.open(now).unwrap_or_default();
    let labels = SessionLabels {
        id: &session.id,
        name: &session.name,
        harness: &session.harness,
        model: session.model.as_deref(),
        effort: session.effort.as_deref(),
        state: session.label_state(),
        agents: session.agents.len(),
        focus: session.focus.as_deref(),
        quota: quota.as_deref(),
        directory: &session.directory,
    };
    ork_herdr::sync(
        context,
        &labels,
        |id| open.iter().any(|other| other.id == id),
        |id| open.iter().any(|other| other.id == id && other.is_busy()),
    )
}

fn maybe_refresh_quota(home: &Home, session: &Session, environment: &Environment) {
    if session.state != State::Working || environment.herdr.is_none() {
        return;
    }
    let Some(executable) = &environment.executable else {
        return;
    };
    if !quota::can_probe(&session.harness, &session.account, environment) {
        return;
    }
    let now = environment::now().as_secs();
    Quota::new(home.root()).spawn_refresh(&session.harness, &session.account, now, || {
        Command::new(executable)
            .args([
                "quota", "--harness", &session.harness, "--session", &session.id,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|child| child.id())
    });
}

fn session_account(sessions: &Sessions, harness: &str, id: &str, now: u64) -> String {
    sessions
        .get(harness, id, now)
        .map_or_default(|session| session.account)
}

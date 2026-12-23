//! Bridges sessions, cached quota readings, and workers to Herdr terminal labels.

use std::collections::BTreeMap;
use std::process::{Command, Stdio};

use ork_delegation::Record;
use ork_herdr::{SessionLabels, WorkerTerminal};
use ork_home::Home;
use ork_quota::Quota;
use ork_sessions::{Recorded, Session, Sessions, State, caption};

use crate::commands::quota;
use crate::environment::{self, Environment};

/// What a hook wants synced and cleared in one Herdr interaction.
pub(crate) struct Sync<'a> {
    pub(crate) harness: &'a str,
    pub(crate) id: &'a str,
    pub(crate) replaced: Option<&'a str>,
    pub(crate) gone: &'a [String],
}

/// Updates a session's Herdr labels from a hook, and starts a background quota refresh if due.
pub(crate) fn sync_from_hook(
    home: &Home,
    sessions: &Sessions,
    harness: &str,
    id: &str,
    environment: &Environment,
) {
    sync_session(
        home,
        sessions,
        &Sync {
            harness,
            id,
            replaced: None,
            gone: &[],
        },
        environment,
    );
}

/// Updates a session's Herdr labels, clears any `gone` ids in the same connection, and starts a
/// background quota refresh if due.
pub(crate) fn sync_session(
    home: &Home,
    sessions: &Sessions,
    sync: &Sync<'_>,
    environment: &Environment,
) {
    if environment.is_worker || environment.herdr.is_none() {
        return;
    }
    let now = environment::now().as_secs();
    let open = sessions.open(now).unwrap_or_default();
    let gone: Vec<&str> = sync
        .gone
        .iter()
        .map(String::as_str)
        .filter(|id| !open.iter().any(|other| other.id == *id))
        .collect();
    let Some(session) = sessions.get(sync.harness, sync.id, now) else {
        clear_many(environment, &gone);
        return;
    };
    if write_labels(home, &open, &session, sync.replaced, &gone, environment) {
        maybe_refresh_quota(home, &session, environment);
    }
}

/// Syncs or refreshes Herdr after a command or tool step, clearing any `gone` ids in one call.
pub(crate) fn after_step(
    home: &Home,
    sessions: &Sessions,
    harness: &str,
    id: &str,
    state: (bool, &[String]),
    environment: &Environment,
) {
    let (changed, gone) = state;
    if changed {
        sync_session(
            home,
            sessions,
            &Sync {
                harness,
                id,
                replaced: None,
                gone,
            },
            environment,
        );
    } else {
        clear_owned(environment, gone);
        refresh_if_due(home, sessions, harness, id, environment);
    }
}

/// Syncs a recorded session and clears any pruned or discovered gone ids in one Herdr interaction.
pub(crate) fn sync_recorded(
    recorded: &Recorded,
    force: bool,
    extra_gone: &[String],
    home: &Home,
    sessions: &Sessions,
    environment: &Environment,
) {
    let mut gone: Vec<String> = recorded
        .gone
        .iter()
        .filter(|it| it.unlabel)
        .map(|it| it.session.id.clone())
        .collect();
    for id in extra_gone {
        if !gone.contains(id) {
            gone.push(id.clone());
        }
    }
    let replaced = recorded.replaced.as_ref().map(|old| old.id.as_str());
    if force || recorded.changed || replaced.is_some() {
        sync_session(
            home,
            sessions,
            &Sync {
                harness: &recorded.session.harness,
                id: &recorded.session.id,
                replaced,
                gone: &gone,
            },
            environment,
        );
    } else {
        clear_owned(environment, &gone);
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
    if environment.is_worker || environment.herdr.is_none() {
        return;
    }
    let now = environment::now().as_secs();
    let open = sessions.open(now).unwrap_or_default();
    let _ = write_labels(home, &open, session, None, &[], environment);
}

/// Removes the labels of several gone sessions from Herdr in one interaction.
pub(crate) fn clear_many(environment: &Environment, ids: &[&str]) {
    if environment.is_worker || ids.is_empty() {
        return;
    }
    if let Some(context) = &environment.herdr {
        ork_herdr::clear_many(context, ids);
    }
}

/// Removes the labels of owned session id strings from Herdr in one interaction.
pub(crate) fn clear_owned(environment: &Environment, ids: &[String]) {
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    clear_many(environment, &refs);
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
    open: &[Session],
    session: &Session,
    replaced: Option<&str>,
    gone: &[&str],
    environment: &Environment,
) -> bool {
    let Some(context) = &environment.herdr else {
        return false;
    };
    let quota = Quota::new(home.root())
        .cached_for_model(&session.harness, &session.account, session.model.as_deref())
        .and_then(|slice| serde_json::to_string(&slice).ok());
    let labels = SessionLabels {
        id: &session.id,
        replaced,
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
        gone,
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

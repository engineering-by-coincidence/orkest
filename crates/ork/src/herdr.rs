//! Bridges sessions, cached quota readings, and workers to Herdr terminal labels.

use std::collections::BTreeMap;
use std::process::{Command, Stdio};
use std::time::Instant;

use ork_delegation::Record;
use ork_herdr::{SessionLabels, WorkerTerminal};
use ork_home::Home;
use ork_quota::Quota;
use ork_sessions::{Recorded, Session, Sessions, State, caption};

use crate::commands::quota;
use crate::environment::{self, Environment};

/// Syncs or refreshes Herdr after a command or tool step, clearing any `gone` ids in one call. What
/// Herdr missed at an earlier event is synced now.
pub(crate) fn after_step(
    home: &Home,
    sessions: &Sessions,
    (harness, id): (&str, &str),
    (changed, gone): (bool, &[String]),
    deadline: Instant,
    environment: &Environment,
) {
    if changed || sessions.has_old_labels(harness, id) {
        let target = (harness, id);
        sync_session(
            home,
            sessions,
            target,
            (None, gone),
            Some(deadline),
            environment,
        );
    } else {
        clear_owned(environment, gone, Some(deadline));
        refresh_if_due(home, sessions, (harness, id), deadline, environment);
    }
}

/// Syncs a recorded session and clears any pruned or discovered gone ids in one Herdr interaction.
pub(crate) fn sync_recorded(
    recorded: &Recorded,
    (force, extra_gone): (bool, &[String]),
    home: &Home,
    sessions: &Sessions,
    deadline: Instant,
    environment: &Environment,
) {
    let mut gone: Vec<String> = recorded
        .gone
        .iter()
        .filter(|it| it.unlabel)
        .map(|it| it.session.id.clone())
        .chain(extra_gone.iter().cloned())
        .collect();
    gone.sort();
    gone.dedup();
    let replaced = recorded.replaced.as_ref().map(|old| old.id.as_str());
    let target = (&recorded.session.harness[..], &recorded.session.id[..]);
    let is_behind = || sessions.has_old_labels(target.0, target.1);
    if force || recorded.changed || replaced.is_some() || is_behind() {
        sync_session(
            home,
            sessions,
            target,
            (replaced, &gone),
            Some(deadline),
            environment,
        );
    } else {
        clear_owned(environment, &gone, Some(deadline));
    }
}

/// Updates a session's Herdr labels, clears any `gone` ids in the same connection, and starts a
/// background quota refresh if due.
fn sync_session(
    home: &Home,
    sessions: &Sessions,
    target: (&str, &str),
    (replaced, gone): (Option<&str>, &[String]),
    deadline: Option<Instant>,
    environment: &Environment,
) {
    if environment.is_worker || environment.herdr.is_none() {
        return;
    }
    let now = environment::now().as_secs();
    let open = sessions.open(now).unwrap_or_default();
    let gone: Vec<&str> = gone
        .iter()
        .map(String::as_str)
        .filter(|id| !open.iter().any(|other| other.id == *id))
        .collect();
    let Some(session) = sessions.get(target.0, target.1, now) else {
        if let Some(ctx) = environment.herdr.as_ref().filter(|_| !gone.is_empty()) {
            ork_herdr::clear_many(ctx, &gone, deadline);
        }
        return;
    };
    if write_labels(
        (home, sessions),
        &open,
        &session,
        (replaced, &gone),
        deadline,
        environment,
    ) {
        renew_quotas(home, sessions, &session, deadline, environment);
        maybe_refresh_quota(home, &session, environment);
    }
}

/// Checks whether a working session in Herdr shows an old quota or needs a background refresh of it
/// when its file on disk did not change on this step.
fn refresh_if_due(
    home: &Home,
    sessions: &Sessions,
    (harness, id): (&str, &str),
    deadline: Instant,
    environment: &Environment,
) {
    if environment.is_worker || environment.herdr.is_none() {
        return;
    }
    let now = environment::now().as_secs();
    let Some(session) = sessions.get(harness, id, now) else {
        return;
    };
    renew_quotas(home, sessions, &session, Some(deadline), environment);
    if Quota::new(home.root()).needs_background_refresh(harness, &session.account, now) {
        maybe_refresh_quota(home, &session, environment);
    }
}

/// Puts a new reading of the account of `session` on every open session of that account. Only one of
/// them asks for it, and none does while something else on this machine keeps it fresh.
pub(crate) fn renew_quotas(
    home: &Home,
    sessions: &Sessions,
    session: &Session,
    deadline: Option<Instant>,
    environment: &Environment,
) {
    let Some(context) = &environment.herdr else {
        return;
    };
    let (store, harness, account) = (Quota::new(home.root()), &session.harness, &session.account);
    let Some(read) = store.read_since_labels(harness, account) else {
        return;
    };
    // Noted first, so that a Herdr that does not answer holds up one step and not every one.
    store.note_labels(harness, account, read);
    let open = sessions
        .open(environment::now().as_secs())
        .unwrap_or_default();
    let quotas = open
        .iter()
        .filter(|it| it.harness == *harness && it.account == *account)
        .map(|it| (it.id.as_str(), quota_label(home, it).unwrap_or_default()))
        .collect();
    ork_herdr::renew_quotas(context, &quotas, deadline);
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
    let stores = (home, sessions);
    let _ = write_labels(stores, &open, session, (None, &[]), None, environment);
}

/// Removes the labels of owned session id strings from Herdr in one interaction.
pub(crate) fn clear_owned(environment: &Environment, ids: &[String], deadline: Option<Instant>) {
    if environment.is_worker || ids.is_empty() {
        return;
    }
    if let Some(context) = &environment.herdr {
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        ork_herdr::clear_many(context, &refs, deadline);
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
        "--view".to_owned(),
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

/// Returns true when a terminal carries the session.
fn write_labels(
    (home, sessions): (&Home, &Sessions),
    open: &[Session],
    session: &Session,
    transition: (Option<&str>, &[&str]),
    deadline: Option<Instant>,
    environment: &Environment,
) -> bool {
    let (replaced, gone) = transition;
    let Some(context) = &environment.herdr else {
        return false;
    };
    let quota = quota_label(home, session);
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
    let synced = ork_herdr::sync(
        context,
        &labels,
        gone,
        deadline,
        |id| open.iter().any(|other| other.id == id),
        |id| open.iter().any(|other| other.id == id && other.is_busy()),
    );
    sessions.note_labels(session, synced.is_ok());
    synced.unwrap_or(false)
}

fn quota_label(home: &Home, session: &Session) -> Option<String> {
    quota::windows(home, session).and_then(|slice| serde_json::to_string(&slice).ok())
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

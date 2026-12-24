//! Stopping and verifying `LaunchAgents` and the background mail daemon of the previous tool.

use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::Instant;

use super::copies::Tracker;
use super::json;
use crate::install::Log;
use crate::process::CmdError;

const MAIL_LAUNCH_AGENT: &str = "dev.loftshed.agent-mailbox";
const EARLY_LAUNCH_AGENTS: [&str; 3] = [
    "local.monitor.observer", "local.monitor.bar", "local.ai-usage.bar",
];
const BAR_AGENTS: [&str; 2] = ["local.monitor.bar", "local.ai-usage.bar"];

/// What the operating system says about a service or a daemon.
enum State {
    Running,
    Gone,
    CheckFailed(String),
}

pub(super) fn stop_and_move_login_items(tracker: &mut Tracker<'_>, log: &mut Log) {
    let _ = stop_and_move_launch_agents(tracker, log, &EARLY_LAUNCH_AGENTS);
}

pub(super) fn has_pending_mail_service(tracker: &Tracker<'_>) -> bool {
    let home = &tracker.machine.home;
    let has_plist = tracker.machine.is_mac
        && fs::symlink_metadata(
            home.join(format!("Library/LaunchAgents/{MAIL_LAUNCH_AGENT}.plist")),
        )
        .is_ok();
    let has_daemon_state =
        fs::read_to_string(home.join(".cache/orchestrate/mailbox-daemon-v1/state.json"))
            .ok()
            .and_then(|t| json::u32_at(&t, &["pid"]))
            .is_some_and(|p| p > 0);
    has_plist || has_daemon_state
}

pub(super) fn stop_mail_service(tracker: &mut Tracker<'_>, log: &mut Log) {
    if !stop_and_move_launch_agents(tracker, log, &[MAIL_LAUNCH_AGENT]) {
        return;
    }

    let state_path = tracker
        .machine
        .home
        .join(".cache/orchestrate/mailbox-daemon-v1/state.json");
    let Ok(text) = fs::read_to_string(state_path) else {
        return;
    };
    let Some(pid) = json::u32_at(&text, &["pid"]).filter(|&p| p > 0) else {
        return;
    };
    let pid_str = pid.to_string();
    match inspect_mail_daemon(tracker, &pid_str) {
        State::Gone => return,
        State::CheckFailed(reason) => {
            log.problem(&format_ps_problem(&pid_str, &reason));
            return;
        }
        State::Running => {}
    }
    if tracker.machine.is_check {
        tracker.record(log, "stop", "mailbox_daemon.py");
        return;
    }
    if tracker.machine.inspect("kill", &[&pid_str]).is_err() {
        match inspect_mail_daemon(tracker, &pid_str) {
            State::Gone => tracker.record(log, "stop", "mailbox_daemon.py"),
            State::Running => {
                log.problem(&format!("kill {pid_str} failed for mailbox_daemon.py"));
            }
            State::CheckFailed(reason) => {
                log.problem(&format_ps_problem(&pid_str, &reason));
            }
        }
        return;
    }
    match wait_until_gone(tracker, || inspect_mail_daemon(tracker, &pid_str)) {
        State::Gone => tracker.record(log, "stop", "mailbox_daemon.py"),
        State::Running => log.problem(&format!(
            "mailbox_daemon.py (pid {pid_str}) is still running after kill"
        )),
        State::CheckFailed(reason) => {
            log.problem(&format_ps_problem(&pid_str, &reason));
        }
    }
}

fn stop_and_move_launch_agents(tracker: &mut Tracker<'_>, log: &mut Log, labels: &[&str]) -> bool {
    if !tracker.machine.is_mac {
        return true;
    }
    let present: Vec<&str> = labels
        .iter()
        .copied()
        .filter(|label| {
            let rel = format!("Library/LaunchAgents/{label}.plist");
            fs::symlink_metadata(tracker.machine.home.join(rel)).is_ok()
        })
        .collect();
    if present.is_empty() {
        return true;
    }
    if !tracker.machine.is_check && resolve_uid(tracker).is_none() {
        log.problem("id -u failed; could not unload launch agents");
        return false;
    }
    let mut all_unloaded = true;
    for label in present {
        if let Some(uid) = tracker.uid.as_deref() {
            let target = format!("gui/{uid}/{label}");
            let _ = tracker.machine.inspect("launchctl", &["bootout", &target]);
            if !confirm_launchctl_unloaded(tracker, log, label, &target) {
                all_unloaded = false;
                continue;
            }
        }
        tracker.record(log, "stop", label);
        let rel = PathBuf::from(format!("Library/LaunchAgents/{label}.plist"));
        if tracker.move_away(log, &rel) && BAR_AGENTS.contains(&label) {
            tracker.flags.had_quota_display = true;
        }
    }
    all_unloaded
}

fn confirm_launchctl_unloaded(
    tracker: &Tracker<'_>,
    log: &mut Log,
    label: &str,
    target: &str,
) -> bool {
    // launchctl does not wait for the end of what it has unloaded.
    let what = match wait_until_gone(tracker, || inspect_launch_agent(tracker, target)) {
        State::Gone => return true,
        State::Running => "is still running".to_owned(),
        State::CheckFailed(reason) => format!("could not be checked ({reason})"),
    };
    log.problem(&format!(
        "{label} {what}; left ~/Library/LaunchAgents/{label}.plist where it is"
    ));
    false
}

fn inspect_launch_agent(tracker: &Tracker<'_>, target: &str) -> State {
    match tracker.machine.inspect("launchctl", &["print", target]) {
        Ok(_) => State::Running,
        Err(err) if err.code == Some(113) => State::Gone,
        Err(err) => State::CheckFailed(reason("launchctl print", &err)),
    }
}

fn reason(what: &str, error: &CmdError) -> String {
    match (error.detail(), error.code) {
        (detail, _) if !detail.is_empty() => detail,
        (_, Some(code)) => format!("{what} ended with {code}"),
        (_, None) => format!("could not run {what}"),
    }
}

fn resolve_uid<'a>(tracker: &'a mut Tracker<'_>) -> Option<&'a str> {
    if tracker.uid.is_none() {
        tracker.uid = tracker
            .machine
            .call("id", &["-u"])
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
    }
    tracker.uid.as_deref()
}

fn inspect_mail_daemon(tracker: &Tracker<'_>, pid_str: &str) -> State {
    match tracker
        .machine
        .inspect("ps", &["-o", "command=", "-p", pid_str])
    {
        Ok(stdout) if stdout.contains("mailbox_daemon.py") => State::Running,
        Ok(_) => State::Gone,
        Err(err)
            if err.code == Some(1)
                && err.stdout.trim().is_empty()
                && err.stderr.trim().is_empty() =>
        {
            State::Gone
        }
        Err(err) => State::CheckFailed(reason("ps", &err)),
    }
}

/// Asks until it is gone, or until the time for that is over.
fn wait_until_gone(tracker: &Tracker<'_>, inspect: impl Fn() -> State) -> State {
    let deadline = Instant::now() + tracker.machine.stop_timeout;
    loop {
        let state = inspect();
        if !matches!(state, State::Running) || Instant::now() >= deadline {
            return state;
        }
        thread::sleep(tracker.machine.stop_poll);
    }
}

fn format_ps_problem(pid_str: &str, reason: &str) -> String {
    format!("could not check mailbox_daemon.py (pid {pid_str}): {reason}")
}

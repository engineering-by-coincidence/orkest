//! Policy and allowance checks before starting a delegated worker.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ork_delegation::{Order, Policy};
use ork_harness::{Launcher, Worker};
use ork_home::Home;
use ork_sessions::in_main_worktree;

use crate::age::until;
use crate::commands::quota;
use crate::environment::{self, Environment};
use crate::error::Error;

/// Refuses what the user does not allow to be used there, and reports whether policy allows
/// spending bought credits.
pub(super) fn check_policy(
    order: &Order,
    environment: &Environment,
) -> Result<(bool, PathBuf), Error> {
    let user_home = environment.user_home.as_deref();
    let user_home = user_home.ok_or_else(|| io::Error::other("HOME is not an absolute path"));
    let policy = user_home.and_then(Policy::read).map_err(Error::Policy)?;
    let file = policy.file().to_path_buf();
    if policy.exists()
        && let Some(worktree) = ork_sessions::broken_worktree(&order.directory)
    {
        return Err(Error::BrokenWorktree {
            worktree,
            policy: file,
        });
    }
    // A worktree can be anywhere, and still belongs to its repository.
    let places = [&*order.directory, &in_main_worktree(&order.directory)];
    let allows_credits = policy.check(order, &places).map_err(Error::NotAllowed)?;
    Ok((allows_credits, file))
}

/// Checks the account's allowance before starting a worker. Returns a one-line note when going on
/// spends bought credits that the policy allows, and whether a reading from the last hour had
/// allowance left in every matching limit.
pub(super) fn check_allowance(
    launcher: &Launcher,
    order: &Order,
    allows_credits: bool,
    policy_file: &Path,
    home: &Home,
    environment: &Environment,
) -> Result<(Option<String>, Option<Duration>), Error> {
    let Some(reading) =
        quota::reading_for(launcher.worker, launcher, &order.account, home, environment)
    else {
        return Ok((None, None));
    };
    let now = environment::now().as_secs();
    let allowance_for = reading
        .allowance_left_for(&order.model, now, 3600)
        .map(Duration::from_secs);
    let Some(exhausted) = reading.used_up(&order.model, now) else {
        return Ok((None, allowance_for));
    };
    if exhausted.has_credits && allows_credits {
        let note = format!(
            "the {} allowance on the account of {} is used up; spending bought credits as allowed \
             by policy",
            exhausted.window, order.account
        );
        return Ok((Some(note), None));
    }
    let reset = exhausted
        .resets
        .filter(|time| *time > now)
        .map_or_else(String::new, |time| {
            format!(", and resets in {}", until(time - now))
        });
    let reason = if exhausted.has_credits {
        format!(
            "the {} allowance on the account of {} is used up{reset}; going on would spend its \
             bought credits\nonly the user allows that, with \"credits\": true in {}",
            exhausted.window,
            order.account,
            policy_file.display()
        )
    } else {
        format!(
            "the {} allowance on the account of {} is used up{reset}",
            exhausted.window, order.account
        )
    };
    Err(Error::AllowanceUsedUp(reason))
}

pub(super) fn watched_codex_home(
    launcher: &Launcher,
    order: &Order,
    allows_credits: bool,
    environment: &Environment,
) -> Option<PathBuf> {
    let vars = Worker::Codex.account_variables();
    if launcher.worker != Worker::Codex || allows_credits || vars.contains(&order.account.as_str())
    {
        return None;
    }
    let usual = || {
        environment
            .user_home
            .as_ref()
            .map(|h| h.join(Worker::Codex.usual_home()))
    };
    launcher.home.clone().or_else(usual)
}

//! Copying the ignored files that a linked Git worktree needs from its main worktree.
//!
//! Nothing here reads the process environment or touches an agent's variables. File contents are
//! copied byte for byte and never read as text, parsed or shown.

mod copy;
mod git;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::copy::{CopyOutcome, copy_one, destination_needed, is_safe_relative, source_size};
use crate::git::GitError;

/// Most files copied into a worktree in one go.
pub const MAX_FILES: usize = 200;

/// Most bytes copied into a worktree in one go (50 MB).
pub const MAX_BYTES: u64 = 50 * 1024 * 1024;

/// Shared wall-clock budget for all Git calls of one run.
pub const GIT_PATIENCE: Duration = Duration::from_secs(10);

/// What happened when populating a directory's worktree.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Report {
    /// Relative paths of files copied from the main worktree, in alphabetical order.
    pub copied: Vec<String>,
    /// Why additional files were left out, when a limit was exceeded or Git failed.
    pub left_out: Option<LeftOut>,
    /// Files that could not be inspected or copied because of an I/O error.
    pub failed: Vec<Failure>,
}

/// Why the rest of the files were left out.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LeftOut {
    /// More than [`MAX_FILES`] files would have been copied.
    TooManyFiles { limit: usize },
    /// Together the files exceed [`MAX_BYTES`] bytes.
    TooLarge { limit: u64 },
    /// Git did not finish within [`GIT_PATIENCE`].
    GitTimedOut,
    /// Git was missing or exited with an error.
    GitFailed(String),
}

/// One path that failed an I/O step, with the operating system's reason.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Failure {
    pub path: String,
    pub reason: String,
}

impl Report {
    /// True when nothing was copied, nothing was left out and nothing failed.
    pub fn is_empty(&self) -> bool {
        self.copied.is_empty() && self.left_out.is_none() && self.failed.is_empty()
    }
}

/// Copies missing ignored `.env*` and `.worktreeinclude` files from the main worktree into a linked
/// worktree around `directory`. Does nothing anywhere else, without starting Git.
pub fn populate(directory: &Path, git: Option<&Path>) -> Report {
    populate_within(directory, git, GIT_PATIENCE)
}

fn populate_within(directory: &Path, git: Option<&Path>, patience: Duration) -> Report {
    let Some((worktree, main)) = ork_sessions::linked_worktree(directory) else {
        return Report::default();
    };
    let mut report = Report::default();
    let env_candidates = match root_env_files(&main) {
        Ok(files) => files,
        Err(error) => {
            report.failed.push(Failure {
                path: ".".to_owned(),
                reason: error.to_string(),
            });
            return report;
        }
    };
    let has_include = fs::symlink_metadata(main.join(".worktreeinclude"))
        .is_ok_and(|metadata| metadata.file_type().is_file());
    if env_candidates.is_empty() && !has_include {
        return report;
    }

    let deadline = Instant::now() + patience;
    let selected_envs = match git::filter_ignored(git, &main, &env_candidates, deadline) {
        Ok(ignored) => ignored,
        Err(error) => {
            report.left_out = Some(into_left_out(error));
            env_candidates
        }
    };
    let include_candidates = if has_include && report.left_out.is_none() {
        match git::included(git, &main, deadline) {
            Ok(paths) => without_duplicates(paths, &selected_envs),
            Err(error) => {
                report.left_out = Some(into_left_out(error));
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };

    let env_plan = plan(&main, &worktree, selected_envs, &mut report.failed);
    let include_plan = plan(&main, &worktree, include_candidates, &mut report.failed);
    let chosen = apply_limits(env_plan, include_plan, &mut report.left_out);
    execute(&main, &worktree, chosen, &mut report);
    report
}

fn root_env_files(main: &Path) -> std::io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(main)? {
        let entry = entry?;
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str().filter(|name| name.starts_with(".env")) else {
            continue;
        };
        if fs::symlink_metadata(entry.path()).is_ok_and(|meta| meta.file_type().is_file()) {
            names.push(name.to_owned());
        }
    }
    names.sort();
    Ok(names)
}

fn without_duplicates(paths: Vec<String>, already: &[String]) -> Vec<String> {
    let env_set: BTreeSet<&str> = already.iter().map(String::as_str).collect();
    let unique: BTreeSet<String> = paths
        .into_iter()
        .filter(|path| !env_set.contains(path.as_str()))
        .collect();
    unique.into_iter().collect()
}

fn plan(
    main: &Path,
    worktree: &Path,
    candidates: Vec<String>,
    failed: &mut Vec<Failure>,
) -> Vec<(String, u64)> {
    let mut planned = Vec::new();
    for path in candidates {
        if !is_safe_relative(&path) {
            continue;
        }
        let size = match source_size(main, &path) {
            Ok(Some(size)) => size,
            Ok(None) => continue,
            Err(error) => {
                failed.push(Failure {
                    path,
                    reason: error.to_string(),
                });
                continue;
            }
        };
        match destination_needed(worktree, &path) {
            Ok(true) => planned.push((path, size)),
            Ok(false) => {}
            Err(error) => failed.push(Failure {
                path,
                reason: error.to_string(),
            }),
        }
    }
    planned
}

fn apply_limits(
    env_plan: Vec<(String, u64)>,
    include_plan: Vec<(String, u64)>,
    left_out: &mut Option<LeftOut>,
) -> Vec<String> {
    let env_bytes = total_bytes(&env_plan);
    let include_bytes = total_bytes(&include_plan);
    if env_plan.len() > MAX_FILES {
        left_out.get_or_insert(LeftOut::TooManyFiles { limit: MAX_FILES });
        return fitting_prefix(env_plan, left_out);
    }
    if env_bytes > MAX_BYTES {
        left_out.get_or_insert(LeftOut::TooLarge { limit: MAX_BYTES });
        return fitting_prefix(env_plan, left_out);
    }
    if env_plan.len().saturating_add(include_plan.len()) > MAX_FILES {
        left_out.get_or_insert(LeftOut::TooManyFiles { limit: MAX_FILES });
        return env_plan.into_iter().map(|(path, _)| path).collect();
    }
    if env_bytes.saturating_add(include_bytes) > MAX_BYTES {
        left_out.get_or_insert(LeftOut::TooLarge { limit: MAX_BYTES });
        return env_plan.into_iter().map(|(path, _)| path).collect();
    }
    env_plan
        .into_iter()
        .chain(include_plan)
        .map(|(path, _)| path)
        .collect()
}

fn fitting_prefix(plan: Vec<(String, u64)>, left_out: &mut Option<LeftOut>) -> Vec<String> {
    let mut chosen = Vec::new();
    let mut bytes: u64 = 0;
    for (path, size) in plan {
        if chosen.len() >= MAX_FILES {
            left_out.get_or_insert(LeftOut::TooManyFiles { limit: MAX_FILES });
            break;
        }
        let next = bytes.saturating_add(size);
        if next > MAX_BYTES {
            left_out.get_or_insert(LeftOut::TooLarge { limit: MAX_BYTES });
            continue;
        }
        bytes = next;
        chosen.push(path);
    }
    chosen
}

fn total_bytes(plan: &[(String, u64)]) -> u64 {
    plan.iter()
        .fold(0_u64, |sum, (_, size)| sum.saturating_add(*size))
}

fn execute(main: &Path, worktree: &Path, paths: Vec<String>, report: &mut Report) {
    let mut bytes: u64 = 0;
    for path in paths {
        let remaining = MAX_BYTES.saturating_sub(bytes);
        match copy_one(main, worktree, &path, remaining) {
            Ok(CopyOutcome::Copied(written)) => {
                bytes = bytes.saturating_add(written);
                report.copied.push(path);
            }
            Ok(CopyOutcome::Skipped) => {}
            Ok(CopyOutcome::TooLarge) => {
                report
                    .left_out
                    .get_or_insert(LeftOut::TooLarge { limit: MAX_BYTES });
            }
            Err(error) => report.failed.push(Failure {
                path,
                reason: error.to_string(),
            }),
        }
    }
    report.copied.sort();
}

fn into_left_out(error: GitError) -> LeftOut {
    match error {
        GitError::Missing => LeftOut::GitFailed("git is not on PATH".to_owned()),
        GitError::TimedOut => LeftOut::GitTimedOut,
        GitError::TooMany => LeftOut::TooManyFiles { limit: MAX_FILES },
        GitError::Failed(reason) => LeftOut::GitFailed(reason),
    }
}

#[cfg(test)]
mod tests;

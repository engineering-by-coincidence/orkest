//! What would be lost with a linked worktree, or hard to find again.

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ork_sessions::LinkedWorktree;

use crate::git::{self, GitError, filter_ignored};
use crate::place::FOLDER;
use crate::state::State;

/// The most time for each question about one worktree.
const PATIENCE: Duration = Duration::from_mins(1);

/// What Git keeps in the directory of a worktree while something has stopped halfway there, such as
/// changes that it has put aside for a rebase.
const HALFWAY: [&str; 8] = [
    "BISECT_LOG", "CHERRY_PICK_HEAD", "MERGE_HEAD", "REVERT_HEAD", "rebase-apply", "rebase-merge",
    "refs/worktree", "sequencer",
];

/// The first thing that keeps the worktree. To look for other repositories in it takes long, and is
/// only needed for one that could go.
pub(crate) fn state(
    main: &Path,
    git: Option<&Path>,
    checkout: &LinkedWorktree,
    is_idle: bool,
) -> Result<State, GitError> {
    let path = &*checkout.worktree;
    let changes = ["status", "--porcelain", "--untracked-files=normal"];
    if !ask(git, path, &changes)?.is_empty() {
        return Ok(State::Changed);
    }
    if HALFWAY.iter().any(|it| checkout.git_dir.join(it).exists()) {
        return Ok(State::Halfway);
    }
    if overlooks(git, path)? {
        return Ok(State::Overlooked);
    }
    let made = made_without_a_branch(checkout);
    let mut count = vec!["rev-list", "--count", "HEAD"];
    count.extend(made.iter().map(String::as_str));
    count.extend(["--not", "--remotes"]);
    let commits = ask(git, path, &count)?;
    let commits = commits.trim().parse().map_err(|_| {
        let reason = format!("git counted `{}` commits", commits.trim());
        GitError::Failed(reason)
    })?;
    // After a squash merge, the branch still has the commits. Without a branch, nothing would.
    let has_branch = ork_sessions::branch(path).is_some();
    if commits > 0 && !(has_branch && is_merged(git, path).unwrap_or(false)) {
        return Ok(State::Unpushed { commits });
    }
    if is_idle && let Some(other) = other_repository(path)? {
        return Ok(State::Around { other });
    }
    if has_own_files(main, git, path)? {
        return Ok(State::OwnFiles);
    }
    Ok(State::Finished)
}

/// Every commit that a worktree without a branch was at. Only its own log knows what someone has tried
/// there and left again.
fn made_without_a_branch(checkout: &LinkedWorktree) -> BTreeSet<String> {
    if ork_sessions::branch(&checkout.worktree).is_some() {
        return BTreeSet::new();
    }
    let log = fs::read(checkout.git_dir.join("logs/HEAD")).unwrap_or_default();
    let log = String::from_utf8_lossy(&log);
    let commits = log.lines().filter_map(|line| line.split(' ').nth(1));
    commits.map(str::to_owned).collect()
}

/// True if Git was told to take a file that is there for unchanged, or to skip it.
fn overlooks(git: Option<&Path>, path: &Path) -> Result<bool, GitError> {
    let files = ask(git, path, &["ls-files", "-v", "-z"])?;
    Ok(files.split('\0').any(|line| {
        let (tag, name) = line.split_once(' ').unwrap_or_default();
        let is_skipped = tag.eq_ignore_ascii_case("S");
        // A sparse checkout skips files as well, but leaves them out. A name that is not UTF-8 is not
        // the real one here.
        let is_there = || name.contains('\u{fffd}') || path.join(name).symlink_metadata().is_ok();
        (is_skipped && is_there())
            || (!is_skipped && tag.starts_with(|letter: char| letter.is_ascii_lowercase()))
    }))
}

/// True if one commit on the default branch of the remote makes the same change as all of these
/// together, which is what a squash merge leaves.
fn is_merged(git: Option<&Path>, path: &Path) -> Result<bool, GitError> {
    const DEFAULT: &str = "refs/remotes/origin/HEAD";
    let base = ask(git, path, &["merge-base", DEFAULT, "HEAD"])?;
    // Nothing refers to this commit, so Git drops it again some day.
    let together = [
        "-c",
        "user.name=ork",
        "-c",
        "user.email=ork@localhost",
        "commit-tree",
        "HEAD^{tree}",
        "-m",
        "all",
        "-p",
        base.trim(),
    ];
    let together = ask(git, path, &together)?;
    let found = ask(git, path, &["cherry", DEFAULT, together.trim()])?;
    Ok(found.starts_with('-'))
}

/// Another worktree or repository below this directory. Git would delete one that it ignores.
fn other_repository(path: &Path) -> Result<Option<PathBuf>, GitError> {
    let folder = path.join(FOLDER);
    if fs::read_dir(&folder).is_ok_and(|mut it| it.next().is_some()) {
        return Ok(Some(folder));
    }
    let deadline = Instant::now() + PATIENCE;
    let mut left = vec![path.to_path_buf()];
    while let Some(directory) = left.pop() {
        if Instant::now() > deadline {
            return Err(GitError::TimedOut);
        }
        let is_checkout = directory != path && directory.join(".git").symlink_metadata().is_ok();
        // That is how one without a checkout looks.
        let is_bare = directory.join("HEAD").is_file() && directory.join("objects").is_dir();
        if is_checkout || is_bare {
            return Ok(Some(directory));
        }
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                left.push(entry.path());
            }
        }
    }
    Ok(None)
}

/// True if an ignored `.env` file in its root differs from the one in the main worktree.
fn has_own_files(main: &Path, git: Option<&Path>, path: &Path) -> Result<bool, GitError> {
    let mut names = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.as_bytes().starts_with(b".env") && entry.file_type()?.is_file() {
            let Some(name) = name.to_str() else {
                return Ok(true);
            };
            names.push(name.to_owned());
        }
    }
    let ignored = filter_ignored(git, path, &names, Instant::now() + PATIENCE)?;
    Ok(ignored.iter().any(|name| {
        // The one in the main worktree could be a link to this one.
        let other = fs::canonicalize(main.join(name)).ok();
        let other = other.filter(|it| !it.starts_with(path));
        let (here, there) = (
            fs::read(path.join(name)).ok(),
            other.and_then(|it| fs::read(it).ok()),
        );
        here.is_none() || here != there
    }))
}

pub(crate) fn ask(git: Option<&Path>, path: &Path, arguments: &[&str]) -> Result<String, GitError> {
    git::text(git, path, arguments, Instant::now() + PATIENCE)
}

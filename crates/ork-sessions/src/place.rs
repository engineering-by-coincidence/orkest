//! Where a session works.

use std::fs;
use std::path::{Path, PathBuf};

/// The worktree around a directory, and the project that it belongs to.
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Place {
    pub(crate) worktree: PathBuf,
    /// The directory in which all worktrees of a repository keep what they share.
    pub(crate) project: PathBuf,
}

impl Place {
    /// Outside a repository, the directory stands for both.
    pub(crate) fn of(directory: &Path) -> Self {
        // Two sessions can reach one directory by different paths.
        let directory = fs::canonicalize(directory).unwrap_or_else(|_| directory.to_path_buf());
        let repository = directory.ancestors().find_map(|worktree| {
            let project = shared(&worktree.join(".git"))?;
            Some(Self {
                worktree: worktree.to_path_buf(),
                project,
            })
        });
        repository.unwrap_or_else(|| Self {
            worktree: directory.clone(),
            project: directory,
        })
    }

    /// The same directory in the main worktree, for a real path. Without one, what the worktrees share.
    pub(crate) fn in_main_worktree(&self, directory: &Path) -> PathBuf {
        let below = directory.strip_prefix(&self.worktree).ok();
        let same = self.main_worktree().zip(below);
        same.map_or_else(|| self.project.clone(), |(main, below)| main.join(below))
    }

    /// It is around the directory `.git`, unless git says that nothing is checked out there.
    fn main_worktree(&self) -> Option<&Path> {
        if !self.project.ends_with(".git") {
            return None;
        }
        let config = fs::read_to_string(self.project.join("config")).unwrap_or_default();
        let is_bare = config.lines().any(|line| line.trim() == "bare = true");
        self.project.parent().filter(|_| !is_bare)
    }

    /// What people call the project: `website` for `/work/website/.git` and `/work/website.git`.
    pub(crate) fn name(&self) -> String {
        let names = self.project.ancestors().filter_map(Path::file_name);
        let mut names = names.filter(|name| !matches!(name.to_str(), Some(".git" | ".bare")));
        let name = names.next().unwrap_or_default().to_string_lossy();
        let name = name.strip_suffix(".git").unwrap_or(&name).to_lowercase();
        let words = name.split(|letter: char| !letter.is_alphanumeric());
        let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
        words.join("-")
    }
}

/// Follows `.git` to what the worktrees share. In a worktree that git added, and in a submodule,
/// it is a file that names a directory.
fn shared(git: &Path) -> Option<PathBuf> {
    if git.is_dir() {
        return fs::canonicalize(git).ok();
    }
    let text = fs::read_to_string(git).ok()?;
    let own = git.parent()?.join(text.strip_prefix("gitdir:")?.trim());
    // A submodule has no such file, and shares nothing.
    let shared = fs::read_to_string(own.join("commondir"));
    fs::canonicalize(shared.map_or_else(|_| own.clone(), |path| own.join(path.trim()))).ok()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::Place;

    #[test]
    fn a_project_is_called_what_people_call_it() {
        for (project, name) in [
            ("/work/website/.git", "website"),
            ("/work/website.git", "website"),
            ("/work/website/.bare", "website"),
            ("/work/website/.git/modules/fonts", "fonts"),
            ("/work/My Project (2)/.git", "my-project-2"),
            ("/home/someone/.config", "config"),
            ("/", ""),
        ] {
            let place = Place {
                worktree: PathBuf::new(),
                project: project.into(),
            };
            assert_eq!(place.name(), name, "{project}");
        }
    }
}

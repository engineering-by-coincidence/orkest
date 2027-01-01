//! Where a session works.

use std::fs;
use std::path::{Path, PathBuf};

/// A registered linked Git worktree, its main checkout and its own Git directory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LinkedWorktree {
    pub worktree: PathBuf,
    pub main: PathBuf,
    pub git_dir: PathBuf,
}

/// The root of the worktree around a directory, by its real path. Outside of a repository, the
/// directory itself.
pub fn worktree(directory: &Path) -> PathBuf {
    Place::of(directory).worktree
}

/// The same directory in the main worktree of its repository, for a real path. If there is no such
/// worktree, what all worktrees share. Outside of a repository, the directory itself.
pub fn in_main_worktree(directory: &Path) -> PathBuf {
    Place::of(directory).in_main_worktree(directory)
}

/// The main worktree of the repository around a directory, by its real path. Nothing in a bare
/// repository, in a submodule, outside of a repository, and in one whose Git directory is not in it.
pub fn main_worktree(directory: &Path) -> Option<PathBuf> {
    let place = Place::of(directory);
    let main = fs::canonicalize(place.main_worktree()?).ok()?;
    (place.linked_git.is_some() || place.worktree == main).then_some(main)
}

/// The registered linked worktree around a directory, the main worktree of its repository and its
/// own Git directory, when all three exist. In the main worktree itself, in a bare repository, in
/// a submodule, in an unregistered copy and outside of a repository this is nothing.
pub fn linked_worktree(directory: &Path) -> Option<LinkedWorktree> {
    Place::of(directory).linked_worktree()
}

/// The worktree around a directory, and the project that it belongs to.
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Place {
    pub(crate) worktree: PathBuf,
    /// The directory in which all worktrees of a repository keep what they share.
    pub(crate) project: PathBuf,
    linked_git: Option<PathBuf>,
}

struct GitDir {
    own: PathBuf,
    shared: PathBuf,
    is_linked: bool,
}

impl Place {
    /// Outside a repository, or when the nearest `.git` cannot be trusted, the directory stands
    /// for both.
    pub(crate) fn of(directory: &Path) -> Self {
        // Two sessions can reach one directory by different paths.
        let directory = fs::canonicalize(directory).unwrap_or_else(|_| directory.to_path_buf());
        if let Some((worktree, dir)) = nearest_dot_git(&directory).and_then(git_dir) {
            return Self {
                worktree,
                project: dir.shared,
                linked_git: dir.is_linked.then_some(dir.own),
            };
        }
        Self {
            worktree: directory.clone(),
            project: directory,
            linked_git: None,
        }
    }

    /// The same directory in the main worktree, for a real path. Without one, what the worktrees share.
    pub(crate) fn in_main_worktree(&self, directory: &Path) -> PathBuf {
        let below = directory.strip_prefix(&self.worktree).ok();
        let same = self.main_worktree().zip(below);
        same.map_or_else(|| self.project.clone(), |(main, below)| main.join(below))
    }

    /// The linked worktree, its main worktree and its own Git directory, when registered with Git.
    pub(crate) fn linked_worktree(&self) -> Option<LinkedWorktree> {
        let git_dir = self.linked_git.clone()?;
        let main = fs::canonicalize(self.main_worktree()?).ok()?;
        (self.worktree != main).then(|| LinkedWorktree {
            worktree: self.worktree.clone(),
            main,
            git_dir,
        })
    }

    /// It is around the directory `.git`, unless git says that nothing is checked out there.
    fn main_worktree(&self) -> Option<&Path> {
        if !self.project.ends_with(".git") || is_bare(&self.project) {
            return None;
        }
        self.project.parent()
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

fn nearest_dot_git(directory: &Path) -> Option<&Path> {
    directory
        .ancestors()
        .find(|candidate| fs::symlink_metadata(candidate.join(".git")).is_ok())
}

/// The nearest enclosing directory with a `.git` entry when that `.git` is unregistered or broken.
pub fn broken_worktree(directory: &Path) -> Option<PathBuf> {
    let directory = fs::canonicalize(directory).unwrap_or_else(|_| directory.to_path_buf());
    let candidate = nearest_dot_git(&directory)?;
    git_dir(candidate)
        .is_none()
        .then(|| candidate.to_path_buf())
}

/// Resolves `.git` only when it is a real directory or a registered `.git` file whose Git record
/// points back to `candidate`.
fn git_dir(candidate: &Path) -> Option<(PathBuf, GitDir)> {
    let kind = fs::symlink_metadata(candidate.join(".git"))
        .ok()?
        .file_type();
    if !kind.is_dir() && !kind.is_file() {
        return None;
    }
    let worktree = fs::canonicalize(candidate).ok()?;
    let dot_git = worktree.join(".git");
    if kind.is_dir() {
        return Some((
            worktree,
            GitDir {
                own: dot_git.clone(),
                shared: dot_git,
                is_linked: false,
            },
        ));
    }
    let text = fs::read_to_string(&dot_git).ok()?;
    let own = fs::canonicalize(worktree.join(text.strip_prefix("gitdir:")?.trim())).ok()?;
    let dir = linked_git_dir(&dot_git, &own).or_else(|| separate_git_dir(&worktree, &own))?;
    Some((worktree, dir))
}

fn linked_git_dir(dot_git: &Path, own: &Path) -> Option<GitDir> {
    let shared = fs::canonicalize(own.join(fs::read_to_string(own.join("commondir")).ok()?.trim()))
        .ok()
        .filter(|shared| own.parent() == Some(shared.join("worktrees").as_path()))?;
    let back =
        fs::canonicalize(own.join(fs::read_to_string(own.join("gitdir")).ok()?.trim())).ok()?;
    (back == dot_git).then(|| GitDir {
        own: own.to_path_buf(),
        shared,
        is_linked: true,
    })
}

fn separate_git_dir(worktree: &Path, own: &Path) -> Option<GitDir> {
    if !own.is_dir() || own.join("commondir").exists() {
        return None;
    }
    let config = fs::read_to_string(own.join("config")).unwrap_or_default();
    if let Some(configured) = core_worktree(&config)
        && fs::canonicalize(own.join(configured)).ok().as_deref() != Some(worktree)
    {
        return None;
    }
    Some(GitDir {
        own: own.to_path_buf(),
        shared: own.to_path_buf(),
        is_linked: false,
    })
}

fn is_bare(git_dir: &Path) -> bool {
    fs::read_to_string(git_dir.join("config"))
        .unwrap_or_default()
        .lines()
        .any(|line| {
            line.split_once('=').is_some_and(|(k, v)| {
                k.trim().eq_ignore_ascii_case("bare") && v.trim().eq_ignore_ascii_case("true")
            })
        })
}

fn core_worktree(config: &str) -> Option<&str> {
    let mut in_core = false;
    for line in config.lines().map(str::trim) {
        if let Some(section) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            in_core = section.trim().eq_ignore_ascii_case("core");
        } else if in_core
            && let Some((key, value)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("worktree")
        {
            let path = value.trim().trim_matches('"');
            return (!path.is_empty()).then_some(path);
        }
    }
    None
}

/// The branch checked out in `worktree`, read from its `HEAD` file without starting git.
pub fn branch(worktree: &Path) -> Option<String> {
    let (_, dir) = git_dir(worktree)?;
    if !dir.is_linked && is_bare(&dir.own) {
        return None;
    }
    let head = fs::read_to_string(dir.own.join("HEAD")).ok()?;
    let reference = head.trim().strip_prefix("ref:")?.trim();
    reference
        .strip_prefix("refs/heads/")
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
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
                linked_git: None,
            };
            assert_eq!(place.name(), name, "{project}");
        }
    }
}

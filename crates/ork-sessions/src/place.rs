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

    /// The linked worktree and its main worktree, when this is a linked one that has a main one.
    pub(crate) fn linked_worktree(&self) -> Option<(PathBuf, PathBuf)> {
        let main = fs::canonicalize(self.main_worktree()?).ok()?;
        (self.worktree != main).then(|| (self.worktree.clone(), main))
    }

    /// It is around the directory `.git`, unless git says that nothing is checked out there.
    fn main_worktree(&self) -> Option<&Path> {
        if !self.project.ends_with(".git") {
            return None;
        }
        let config = fs::read_to_string(self.project.join("config")).unwrap_or_default();
        let is_bare = config.lines().any(is_bare_setting);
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

fn is_bare_setting(line: &str) -> bool {
    line.split_once('=').is_some_and(|(key, value)| {
        key.trim().eq_ignore_ascii_case("bare") && value.trim().eq_ignore_ascii_case("true")
    })
}

/// The branch checked out in `worktree`, read from its `HEAD` file without starting git.
pub(crate) fn branch(worktree: &Path) -> Option<String> {
    let dot_git = worktree.join(".git");
    let git_dir = if dot_git.is_dir() {
        let config = fs::read_to_string(dot_git.join("config")).unwrap_or_default();
        if config.lines().any(is_bare_setting) {
            return None;
        }
        dot_git
    } else if dot_git.is_file() {
        let text = fs::read_to_string(&dot_git).ok()?;
        dot_git.parent()?.join(text.strip_prefix("gitdir:")?.trim())
    } else {
        return None;
    };
    let head = fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let reference = head.trim().strip_prefix("ref:")?.trim();
    reference
        .strip_prefix("refs/heads/")
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::{Place, branch};

    static NEXT: AtomicU32 = AtomicU32::new(0);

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

    #[test]
    fn only_a_linked_worktree_of_a_non_bare_repository_has_a_main_worktree() {
        let root = std::env::temp_dir().join(format!(
            "ork-place-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let main = root.join("main");
        let linked = root.join("linked");
        let sub = main.join("sub");
        let bare = root.join("bare.git");
        let own = main.join(".git/worktrees/linked");
        let module = main.join(".git/modules/sub");
        for dir in [&own, &module, &linked.join("src"), &sub, &bare] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(linked.join(".git"), format!("gitdir: {}\n", own.display())).unwrap();
        fs::write(own.join("commondir"), "../..\n").unwrap();
        fs::write(sub.join(".git"), format!("gitdir: {}\n", module.display())).unwrap();

        let (real_main, real_linked) = (
            fs::canonicalize(&main).unwrap(),
            fs::canonicalize(&linked).unwrap(),
        );
        assert_eq!(Place::of(&root).linked_worktree(), None);
        assert_eq!(Place::of(&main).linked_worktree(), None);
        assert_eq!(Place::of(&sub).linked_worktree(), None);
        assert_eq!(Place::of(&bare).linked_worktree(), None);
        assert_eq!(
            Place::of(&linked.join("src")).linked_worktree(),
            Some((real_linked, real_main))
        );

        fs::write(main.join(".git/config"), "[core]\n\tbare = true\n").unwrap();
        assert_eq!(Place::of(&linked).linked_worktree(), None);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn checked_out_branches_are_read_from_head_without_git() {
        let root = std::env::temp_dir().join(format!(
            "ork-branch-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let main = root.join("main");
        let linked = root.join("linked");
        let own = main.join(".git/worktrees/linked");
        fs::create_dir_all(&own).unwrap();
        fs::create_dir_all(&linked).unwrap();
        fs::write(linked.join(".git"), format!("gitdir: {}\n", own.display())).unwrap();

        assert_eq!(branch(&root), None);
        assert_eq!(branch(&main), None);

        fs::write(main.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(own.join("HEAD"), "ref: refs/heads/feat/herdr-labels\n").unwrap();
        assert_eq!(branch(&main).as_deref(), Some("main"));
        assert_eq!(branch(&linked).as_deref(), Some("feat/herdr-labels"));

        // Detached HEAD has no branch name.
        fs::write(
            own.join("HEAD"),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4\n",
        )
        .unwrap();
        assert_eq!(branch(&linked), None);

        // A bare repository checks out nothing.
        fs::write(main.join(".git/config"), "[core]\n\tbare = true\n").unwrap();
        assert_eq!(branch(&main), None);
        let _ = fs::remove_dir_all(&root);
    }
}

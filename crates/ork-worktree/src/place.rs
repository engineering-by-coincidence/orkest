//! Where the linked worktrees of a repository belong.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

/// The directory in the main worktree for those that agents add. It is hidden, and inside of the
/// repository, where the sandbox of a harness lets them write.
pub const FOLDER: &str = ".worktrees";

/// Where Claude Code puts those of its sub-agents. Only a hook that adds them itself could change that.
const OF_CLAUDE_CODE: &str = ".claude/worktrees";

/// True for a worktree that an agent has added for a task, and not its user somewhere else.
pub(crate) fn is_for_a_task(main: &Path, worktree: &Path) -> bool {
    let folders = [FOLDER, OF_CLAUDE_CODE];
    folders.iter().any(|it| worktree.starts_with(main.join(it)))
}

/// Where the first worktree that these commands add in the wrong place belongs. Each one is its words
/// and the shells around it, from the outermost. For a worktree in the right place, Git is told not to
/// show the folder. A path that only the shell knows is let through.
pub fn misplaced<'a>(
    commands: impl IntoIterator<Item = (&'a [String], &'a [usize])>,
    directory: &Path,
    user_home: Option<&Path>,
) -> Option<PathBuf> {
    let first: (&[usize], _) = (&[], Some(directory.to_path_buf()));
    let mut shells = vec![first];
    for (words, shell) in commands {
        shells.retain(|(outer, _)| shell.starts_with(outer));
        let (innermost, mut place) = shells.pop()?;
        if innermost != shell {
            shells.push((innermost, place.clone()));
        }
        if words.first().is_some_and(|word| word == "cd") {
            let target = words.get(1).filter(|_| words.len() == 2);
            place = target.and_then(|it| resolve(place.as_deref(), it, user_home));
        }
        shells.push((shell, place.clone()));
        let Some((repository, target)) = added(words, place.as_deref(), user_home) else {
            continue;
        };
        let Some(main) = ork_sessions::main_worktree(&repository) else {
            continue;
        };
        let folder = main.join(FOLDER);
        if !target.starts_with(&folder) {
            return Some(folder.join(target.file_name()?));
        }
        // Without that it works as well, and only looks untidy.
        let _ = hide(&main);
    }
    None
}

/// The directory in which a `git worktree add` runs, and the path of the new worktree.
fn added(
    words: &[String],
    place: Option<&Path>,
    user_home: Option<&Path>,
) -> Option<(PathBuf, PathBuf)> {
    let (program, mut rest) = words.split_first()?;
    if Path::new(program).file_name()? != "git" {
        return None;
    }
    let mut directory = place.map(Path::to_path_buf);
    let options = loop {
        rest = match rest {
            [option, value, rest @ ..] if option == "-C" => {
                directory = resolve(directory.as_deref(), value, user_home);
                rest
            }
            [option, _, rest @ ..] if option == "-c" => rest,
            // That names another repository.
            [option, ..] if option.starts_with("--git-dir") => return None,
            [option, rest @ ..] if option.starts_with('-') => rest,
            [noun, verb, rest @ ..] if noun == "worktree" && verb == "add" => break rest,
            _ => return None,
        };
    };
    let directory = directory?;
    let target = resolve(Some(&directory), new_path(options)?, user_home)?;
    Some((directory, target))
}

/// The first argument of `git worktree add` that is no option.
fn new_path(mut arguments: &[String]) -> Option<&str> {
    loop {
        arguments = match arguments {
            [option, _, rest @ ..] if takes_a_value(option) => rest,
            [end, path, ..] if end == "--" => return Some(path),
            [option, rest @ ..] if option.starts_with('-') => rest,
            [path, ..] => return Some(path),
            [] => return None,
        };
    }
}

/// True for an option whose value is the next word. Git takes a long one that is cut short as well.
fn takes_a_value(option: &str) -> bool {
    matches!(option, "-b" | "-B") || option.len() > 4 && "--reason".starts_with(option)
}

/// The real path that a word names, also if nothing is there yet. Nothing if only the shell knows.
fn resolve(place: Option<&Path>, word: &str, user_home: Option<&Path>) -> Option<PathBuf> {
    if word.contains(['$', '*', '?']) {
        return None;
    }
    let path = match word.strip_prefix('~') {
        Some("") => user_home?.to_path_buf(),
        Some(rest) => user_home?.join(rest.strip_prefix('/')?),
        None if word.starts_with('/') => PathBuf::from(word),
        None => place?.join(word),
    };
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                plain.pop();
            }
            Component::CurDir => {}
            part => plain.push(part),
        }
    }
    let there = plain.ancestors().find_map(|it| {
        let real = fs::canonicalize(it).ok()?;
        Some(real.join(plain.strip_prefix(it).ok()?))
    });
    Some(there.unwrap_or(plain))
}

/// Keeps the folder out of what Git shows, in a repository that does not do so itself.
fn hide(main: &Path) -> io::Result<()> {
    let hides = |text: &String| text.lines().any(|it| it.trim().trim_matches('/') == FOLDER);
    let own = main.join(".git/info/exclude");
    let text = fs::read_to_string(&own).unwrap_or_default();
    if hides(&text) || fs::read_to_string(main.join(".gitignore")).is_ok_and(|it| hides(&it)) {
        return Ok(());
    }
    fs::create_dir_all(main.join(".git/info"))?;
    let line_break = if text.is_empty() || text.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    let mut file = OpenOptions::new().create(true).append(true).open(own)?;
    writeln!(file, "{line_break}/{FOLDER}/")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{new_path, resolve};

    #[test]
    fn the_path_of_a_new_worktree_is_found_among_the_options() {
        for (line, path) in [
            ("../fix", Some("../fix")),
            ("-b topic ../fix origin/main", Some("../fix")),
            ("--detach --reason why -q /tmp/fix HEAD", Some("/tmp/fix")),
            ("--lock --rea why /tmp/fix", Some("/tmp/fix")),
            ("--lock --reason=why /tmp/fix", Some("/tmp/fix")),
            ("-btopic -- -fix", Some("-fix")),
            ("-b topic", None),
            ("", None),
        ] {
            let words: Vec<_> = line.split_whitespace().map(str::to_owned).collect();
            assert_eq!(new_path(&words), path, "{line}");
        }
    }

    #[test]
    fn a_word_is_the_path_that_the_shell_would_make_of_it() {
        let (place, home) = (Path::new("/no-work/site"), Path::new("/no-home"));
        for (word, path) in [
            ("../fix", Some("/no-work/fix")),
            ("./a/../b/", Some("/no-work/site/b")),
            ("/no-such/fix", Some("/no-such/fix")),
            ("~/fix", Some("/no-home/fix")),
            ("~", Some("/no-home")),
            ("~other/fix", None),
            ("$WT/fix", None),
            ("fix-$()", None),
        ] {
            let found = resolve(Some(place), word, Some(home));
            assert_eq!(found.as_deref(), path.map(Path::new), "{word}");
        }
        assert_eq!(resolve(None, "fix", None), None);
    }
}

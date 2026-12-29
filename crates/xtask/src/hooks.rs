//! The git hooks. The scripts in .githooks only forward here, so the rules are tested Rust.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::console::say;
use crate::context::Context;
use crate::{gate, process};

/// Where the hook scripts live, relative to the repository root.
const HOOKS_PATH: &str = ".githooks";

const COMMIT_TYPES: &[&str] = &[
    "build", "chore", "ci", "docs", "feat", "fix", "perf", "refactor", "revert", "test",
];

/// Subjects that git writes itself.
const GENERATED_PREFIXES: &[&str] = &["Merge ", "Revert \"", "amend! ", "fixup! ", "squash! "];

const MAX_SUBJECT: usize = 72;

/// The branch that only moves through pull requests.
const PROTECTED_REF: &str = "refs/heads/main";

/// Points this clone at the repository's hooks.
pub(crate) fn enable(context: &Context) -> bool {
    let enabled = process::run(
        context,
        "git",
        &["config", "core.hooksPath", HOOKS_PATH],
        &[],
    );
    if enabled {
        say("hooks: git now runs the hooks in .githooks");
    }
    enabled
}

/// Enables the hooks the first time a task runs in a clone, so nobody has to remember to.
pub(crate) fn ensure_enabled(context: &Context) {
    if context.ci {
        return;
    }
    let current = process::capture(context, "git", &["config", "--get", "core.hooksPath"]);
    if current.as_deref().map(str::trim) != Some(HOOKS_PATH) {
        enable(context);
    }
}

/// Runs one hook, then the hook of the same name from the machine-wide hooks directory.
pub(crate) fn run(context: &Context, name: &str, arguments: &[&str]) -> bool {
    let mut input = Vec::new();
    // Git runs hooks with GIT_DIR and related variables set; cargo and tests must not inherit them.
    let cargo_context = context.without_git_for_cargo();
    let passed = match name {
        "pre-commit" => gate::check(&cargo_context, false),
        "commit-msg" => commit_msg(&cargo_context, arguments),
        "pre-push" => {
            // Git lists the refs being pushed on standard input; the global hook needs them too.
            let _ = io::stdin().lock().read_to_end(&mut input);
            pre_push(&cargo_context, &input)
        }
        _ => {
            say(&format!("hook: there is no {name} hook"));
            false
        }
    };
    passed && forward(context, name, arguments, &input)
}

fn commit_msg(context: &Context, arguments: &[&str]) -> bool {
    let Some(file) = arguments.first() else {
        say("commit-msg: git did not pass the message file");
        return false;
    };
    let Ok(message) = fs::read_to_string(context.root.join(file)) else {
        say(&format!("commit-msg: cannot read {file}"));
        return false;
    };
    let subject = message
        .lines()
        .find(|line| !line.starts_with('#'))
        .unwrap_or_default();
    let Some(error) = subject_error(subject) else {
        return true;
    };
    say(&error);
    false
}

fn subject_error(subject: &str) -> Option<String> {
    let problem = subject_problem(subject)?;
    Some(format!(
        "commit-msg: {problem}\n  subject:  {subject}\n  expected: type: description or \
         type(scope): description, where type is one of {COMMIT_TYPES:?}"
    ))
}

/// What is wrong with a commit subject, if anything. An empty subject is left for git to refuse.
fn subject_problem(subject: &str) -> Option<String> {
    if subject.is_empty()
        || GENERATED_PREFIXES
            .iter()
            .any(|prefix| subject.starts_with(prefix))
    {
        return None;
    }
    if subject.chars().count() > MAX_SUBJECT {
        return Some(format!(
            "the subject is longer than {MAX_SUBJECT} characters"
        ));
    }
    let Some((head, description)) = subject.split_once(": ") else {
        return Some("the subject is not of the form type: description".to_owned());
    };
    let head = head.strip_suffix('!').unwrap_or(head);
    let (kind, scope) = match head.split_once('(') {
        Some((kind, rest)) => (kind, Some(rest.strip_suffix(')').unwrap_or_default())),
        None => (head, None),
    };
    if !COMMIT_TYPES.contains(&kind) {
        return Some(format!("{kind:?} is not a commit type"));
    }
    if scope.is_some_and(|scope| !is_scope(scope)) {
        return Some("the scope must be lowercase letters, digits and hyphens".to_owned());
    }
    if description.trim().is_empty() || description.ends_with('.') {
        return Some("the description must say something and not end with a full stop".to_owned());
    }
    None
}

fn is_scope(scope: &str) -> bool {
    let allowed =
        |letter: char| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '-';
    !scope.is_empty() && scope.chars().all(allowed)
}

fn pre_push(context: &Context, input: &[u8]) -> bool {
    let updates = String::from_utf8_lossy(input);
    if !context.ci && updates.lines().any(moves_protected_branch) {
        say("pre-push: main only moves through a pull request; push a branch instead");
        return false;
    }
    // CI runs on Linux only, so this is where the tests run on the developer's own platform.
    gate::test(context)
}

/// True for an update that would move or delete main. Creating it, as the first push does, is fine.
fn moves_protected_branch(update: &str) -> bool {
    let mut fields = update.split_whitespace().skip(2);
    let (Some(remote_ref), Some(remote_id)) = (fields.next(), fields.next()) else {
        return false;
    };
    remote_ref == PROTECTED_REF && remote_id.chars().any(|digit| digit != '0')
}

/// A per-repository core.hooksPath hides the machine-wide one, so its hook is run from here.
fn forward(context: &Context, name: &str, arguments: &[&str], input: &[u8]) -> bool {
    let Some(hook) = global_hook(context, name) else {
        return true;
    };
    start(context, &hook, arguments, input)
}

/// Runs the machine-wide hook. It is a guard, so one that cannot be started refuses.
fn start(context: &Context, hook: &Path, arguments: &[&str], input: &[u8]) -> bool {
    process::feed(context, hook, arguments, input).unwrap_or_else(|| {
        say(&format!(
            "hook: {} could not be started; is it executable?",
            hook.display()
        ));
        false
    })
}

fn global_hook(context: &Context, name: &str) -> Option<PathBuf> {
    let get = ["config", "--global", "--get", "core.hooksPath"];
    let configured = process::capture(context, "git", &get)?;
    let hook = expand_home(configured.trim(), context.user_home.as_deref())?.join(name);
    let ours = context.root.join(HOOKS_PATH).join(name);
    let is_ours = fs::canonicalize(&hook).ok() == fs::canonicalize(&ours).ok();
    (hook.is_file() && !is_ours).then_some(hook)
}

fn expand_home(path: &str, user_home: Option<&Path>) -> Option<PathBuf> {
    if path.is_empty() {
        return None;
    }
    match path.strip_prefix("~/") {
        Some(rest) => Some(user_home?.join(rest)),
        None => Some(PathBuf::from(path)),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use super::{expand_home, moves_protected_branch, run, start, subject_error, subject_problem};
    use crate::context::Context;

    const ZERO: &str = "0000000000000000000000000000000000000000";
    const SOME: &str = "3d3c42e5aac5ba805825da76410c181273ba90b1";

    #[test]
    fn conventional_subjects_pass() {
        for subject in [
            "feat: add the mailbox",
            "fix(store): keep the lease when a write fails",
            "refactor!: drop the legacy home",
            "chore(ci-2): pin the toolchain",
            "Merge branch 'main' into topic",
            "fixup! feat: add the mailbox",
            "",
        ] {
            assert_eq!(subject_problem(subject), None, "{subject}");
        }
    }

    #[test]
    fn other_subjects_are_refused() {
        for subject in [
            "add the mailbox",
            "feature: add the mailbox",
            "feat(Store): add the mailbox",
            "feat(store: add the mailbox",
            "feat(): add the mailbox",
            "feat: add the mailbox.",
            "feat:  ",
            "feat: this subject keeps going well past the seventy-two characters a subject may have",
        ] {
            assert!(subject_problem(subject).is_some(), "{subject}");
        }
        let hint = subject_error("add the mailbox").unwrap();
        assert!(
            hint.contains("expected: type: description or type(scope): description"),
            "{hint}"
        );
    }

    #[test]
    fn only_moving_or_deleting_main_is_refused() {
        let update = |local: &str, remote_ref: &str, remote: &str| {
            moves_protected_branch(&format!("refs/heads/topic {local} {remote_ref} {remote}"))
        };
        assert!(update(SOME, "refs/heads/main", SOME));
        assert!(update(ZERO, "refs/heads/main", SOME));
        assert!(!update(SOME, "refs/heads/main", ZERO));
        assert!(!update(SOME, "refs/heads/topic", SOME));
        assert!(!moves_protected_branch(""));
    }

    #[test]
    fn a_machine_wide_hook_that_cannot_start_refuses() {
        let context = Context::capture();
        assert!(start(&context, Path::new("true"), &[], b""));
        assert!(!start(&context, Path::new("false"), &[], b""));
        assert!(!start(&context, Path::new("/no/such/hook"), &[], b""));
    }

    #[test]
    fn a_tilde_expands_to_the_user_home() {
        let home = Path::new("/users/someone");
        assert_eq!(
            expand_home("~/.hooks", Some(home)),
            Some(PathBuf::from("/users/someone/.hooks"))
        );
        assert_eq!(
            expand_home("/etc/hooks", None),
            Some(PathBuf::from("/etc/hooks"))
        );
        assert_eq!(expand_home("~/.hooks", None), None);
        assert_eq!(expand_home("", Some(home)), None);
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "re-executes this test with GIT_* set in the child environment to verify scrubbing"
    )]
    fn a_hook_starts_cargo_without_git_variables() {
        const PROBE: &str = "XTASK_HOOK_GIT_SCRUB_PROBE";
        if let Some(seen_path) = std::env::var_os(PROBE) {
            let seen_path = PathBuf::from(seen_path);
            let dir = seen_path.parent().unwrap();
            let fake_cargo = dir.join("fake-cargo");
            fs::write(
                &fake_cargo,
                format!("#!/bin/sh\n/usr/bin/env > '{}'\n", seen_path.display()),
            )
            .unwrap();
            fs::set_permissions(&fake_cargo, fs::Permissions::from_mode(0o755)).unwrap();

            let mut context = Context::capture();
            // The pre-push hook discovers adapter tests from the root as well as running Cargo.
            // This probe must never launch the real suites a second time.
            context.root = dir.to_path_buf();
            context.cargo = fake_cargo.into_os_string();
            context.ci = true;
            assert!(run(&context, "pre-push", &[]));
            return;
        }

        let dir = std::env::temp_dir().join(format!("xtask-hook-git-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let seen = dir.join("seen-env");
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "hooks::tests::a_hook_starts_cargo_without_git_variables",
            ])
            .env_clear()
            .env("PATH", &dir)
            .env(PROBE, &seen)
            .env("HOME", &dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_DIR", "/poison/.git")
            .env("GIT_INDEX_FILE", "/poison/.git/index")
            .env("GIT_CONFIG_PARAMETERS", "'user.name=Poison'")
            .env("XTASK_KEEP_THIS", "present")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        let captured = fs::read_to_string(&seen).unwrap_or_default();
        let _ = fs::remove_dir_all(&dir);
        assert!(status.success(), "probe child failed");
        assert!(
            captured
                .lines()
                .any(|line| line == "XTASK_KEEP_THIS=present"),
            "{captured}"
        );
        assert!(
            !captured.lines().any(|line| line.starts_with("GIT_")),
            "GIT_* leaked to cargo:\n{captured}"
        );
    }
}

//! Copying ignored `.env*` and `.worktreeinclude` files into a linked Git worktree.

mod rules;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::harness::{HARNESSES, event, prompt, send};
use crate::support::Sandbox;
use crate::worker::{WORKERS, call, install, print};

const ID: &str = "7f14ca18-174c-45d7-b58a-4d75b91a9110";

/// Real Git repositories inside a sandbox, with `git` placed on the sandbox PATH.
pub(crate) struct Repo {
    pub(crate) sandbox: Sandbox,
    pub(crate) main: PathBuf,
    pub(crate) linked: PathBuf,
}

pub(crate) fn system_git() -> PathBuf {
    [
        "/opt/homebrew/bin/git", "/usr/local/bin/git", "/usr/bin/git",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|path| path.is_file())
    .expect("git is installed on the machine")
}

pub(crate) fn git_in(sandbox: &Sandbox, git: &Path, directory: &Path, arguments: &[&str]) {
    let program = git.to_str().expect("git path is UTF-8");
    let run = sandbox
        .program(program, arguments)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("PATH", "/usr/bin:/bin")
        .in_dir(directory)
        .run();
    assert_eq!(
        run.code,
        Some(0),
        "git {arguments:?} in {}: {}",
        directory.display(),
        run.stderr
    );
}

impl Repo {
    pub(crate) fn new() -> Self {
        let sandbox = Sandbox::new();
        let git = system_git();
        symlink(&git, sandbox.path("bin/git")).expect("git symlink can be created");
        let main = sandbox.path("main");
        let linked = sandbox.path("linked");
        fs::create_dir_all(&main).expect("main directory can be created");
        git_in(&sandbox, &git, &main, &["init", "-q"]);
        git_in(&sandbox, &git, &main, &["config", "user.name", "Tester"]);
        git_in(
            &sandbox,
            &git,
            &main,
            &["config", "user.email", "tester@example.invalid"],
        );
        fs::write(
            main.join(".gitignore"),
            ".env\n.env.*\n!.env.example\nconfig/*.local.json\nextra/\n",
        )
        .expect(".gitignore can be written");
        fs::write(main.join(".env.example"), "PORT=3000\n").expect(".env.example can be written");
        git_in(
            &sandbox,
            &git,
            &main,
            &["add", ".gitignore", ".env.example"],
        );
        git_in(&sandbox, &git, &main, &["commit", "-qm", "chore: initial"]);
        let linked_str = linked.to_str().expect("linked path is UTF-8");
        git_in(
            &sandbox,
            &git,
            &main,
            &["worktree", "add", "-q", "-b", "feat/linked", linked_str],
        );
        Self {
            sandbox,
            main: fs::canonicalize(main).expect("main exists"),
            linked: fs::canonicalize(linked).expect("linked exists"),
        }
    }
}

#[test]
fn claude_code_copies_at_session_start_and_tells_once_at_first_prompt() {
    let repo = Repo::new();
    fs::write(repo.main.join(".env"), "PORT=4100\n").unwrap();
    fs::create_dir_all(repo.main.join("config")).unwrap();
    fs::write(repo.main.join("config/app.local.json"), "{\"ok\":true}\n").unwrap();
    fs::write(repo.main.join(".worktreeinclude"), "config/*.local.json\n").unwrap();

    let start = event(
        "SessionStart",
        ID,
        json!({ "source": "startup", "cwd": repo.linked }),
    );
    // SessionStart outputs nothing, yet the files are already in place before any prompt.
    assert_eq!(send(&repo.sandbox, "claude-code", &start), None);
    assert_eq!(
        fs::read_to_string(repo.linked.join(".env")).unwrap(),
        "PORT=4100\n"
    );
    assert_eq!(
        fs::read_to_string(repo.linked.join("config/app.local.json")).unwrap(),
        "{\"ok\":true}\n"
    );

    // A file added to main after SessionStart is not copied when the already-known session prompts.
    fs::write(repo.main.join(".env.later"), "LATER=1\n").unwrap();
    let first_prompt = prompt("claude-code", ID, repo.linked.to_str().unwrap());
    let told = send(&repo.sandbox, "claude-code", &first_prompt).unwrap();
    let (copied, _) = told.split_once("\n\n").expect("the guide follows");
    assert_eq!(
        copied,
        "Copied from the main checkout: .env, config/app.local.json."
    );
    assert!(!repo.linked.join(".env.later").exists());

    // Subsequent prompts neither copy nor repeat the message.
    assert_eq!(send(&repo.sandbox, "claude-code", &first_prompt), None);
}

#[test]
fn codex_and_antigravity_copy_and_tell_once_at_first_prompt() {
    for harness in ["codex", "antigravity"] {
        let repo = Repo::new();
        fs::write(repo.main.join(".env"), "A=1\n").unwrap();
        fs::write(repo.main.join(".env.local"), "B=2\n").unwrap();

        let first = prompt(harness, ID, repo.linked.to_str().unwrap());
        let told = send(&repo.sandbox, harness, &first).unwrap();
        assert!(
            told.contains("Copied from the main checkout: .env, .env.local."),
            "{harness}: {told}"
        );
        if harness == "antigravity" {
            assert!(told.contains("This session is called "), "{told}");
        }
        assert_eq!(
            fs::read_to_string(repo.linked.join(".env")).unwrap(),
            "A=1\n"
        );

        // Known sessions do not copy again or repeat the notice.
        fs::write(repo.main.join(".env.after"), "C=3\n").unwrap();
        assert_eq!(send(&repo.sandbox, harness, &first), None);
        assert!(!repo.linked.join(".env.after").exists());
    }
}

#[test]
fn nothing_is_said_when_nothing_was_copied_and_workers_skip_hook_copying() {
    for (harness, _) in HARNESSES {
        let repo = Repo::new();
        let first = prompt(harness, ID, repo.linked.to_str().unwrap());
        let text = send(&repo.sandbox, harness, &first).unwrap();
        assert!(!text.contains("main checkout"), "{harness}: {text}");
    }

    // Hook invocations from a worker of `ork run` (ORK_RUN set) never copy files.
    let repo = Repo::new();
    fs::write(repo.main.join(".env"), "WORKER=1\n").unwrap();
    for (harness, _) in HARNESSES {
        let start = if harness == "claude-code" {
            event(
                "SessionStart",
                ID,
                json!({ "source": "startup", "cwd": repo.linked }),
            )
        } else {
            prompt(harness, ID, repo.linked.to_str().unwrap())
        };
        let run = repo
            .sandbox
            .prepare(&["hook", harness])
            .env("ORK_RUN", "1")
            .input(&start.to_string())
            .run();
        assert_eq!((run.code, run.stdout.as_str()), (Some(0), ""));
        assert!(!repo.linked.join(".env").exists(), "{harness}");
    }
}

#[test]
fn ork_run_copies_before_worker_starts_and_ork_consult_does_not() {
    let repo = Repo::new();
    fs::write(repo.main.join(".env"), "SECRET_TOKEN=xyz_never_shown\n").unwrap();
    fs::create_dir_all(repo.main.join("config")).unwrap();
    fs::write(
        repo.main.join("config/app.local.json"),
        "{\"key\":\"xyz_never_shown\"}\n",
    )
    .unwrap();
    fs::write(repo.main.join(".worktreeinclude"), "config/*.local.json\n").unwrap();

    // Consult only reads: it copies nothing and says nothing about copied files.
    install(&repo.sandbox, "codex", &print(WORKERS[1].2));
    let consult = repo.sandbox.ork(&[
        "consult", "--harness", "codex", "--model", "m-1", "--in", "linked", "Review it.",
    ]);
    assert_eq!(consult.code, Some(0), "{}", consult.stderr);
    assert!(!repo.linked.join(".env").exists());
    assert!(!call(&repo.sandbox).input.contains("main checkout"));

    // Run copies before the worker starts, so the worker already finds the files on disk.
    let marker = repo.sandbox.path("saw-env");
    let check_on_disk = format!(
        "test -f '{}' && test -f '{}' && echo yes > '{}'\n{}",
        repo.linked.join(".env").display(),
        repo.linked.join("config/app.local.json").display(),
        marker.display(),
        print(WORKERS[1].2)
    );
    install(&repo.sandbox, "codex", &check_on_disk);
    let run = repo.sandbox.ork(&[
        "run", "--harness", "codex", "--model", "m-1", "--in", "linked", "Build it.",
    ]);
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), "ANSWER\n"));
    assert_eq!(fs::read_to_string(&marker).unwrap(), "yes\n");

    let first_call = call(&repo.sandbox);
    assert!(
        first_call
            .input
            .contains("Copied from the main checkout: .env, config/app.local.json."),
        "{}",
        first_call.input
    );
    // The agent's environment is untouched and values are never read, shown or logged.
    for variable in &first_call.variables {
        assert!(!variable.starts_with("SECRET_TOKEN="), "{variable}");
        assert!(!variable.contains("xyz_never_shown"), "{variable}");
    }
    for text in [&first_call.input, &run.stdout, &run.stderr] {
        assert!(!text.contains("xyz_never_shown"), "{text}");
    }

    // Continuing the run does not copy newly added files or repeat the notice.
    fs::write(repo.main.join(".env.second"), "MORE=1\n").unwrap();
    let again = repo.sandbox.ork(&["run", "--after", "2", "Go on."]);
    assert_eq!(again.code, Some(0), "{}", again.stderr);
    assert!(!repo.linked.join(".env.second").exists());
    assert!(!call(&repo.sandbox).input.contains("main checkout"));
}

#[test]
fn every_worker_harness_learns_which_files_were_copied() {
    for (harness, program, output) in WORKERS {
        let repo = Repo::new();
        fs::write(repo.main.join(".env"), "PORT=5000\n").unwrap();
        install(&repo.sandbox, program, &print(output));
        let run = repo.sandbox.ork(&[
            "run", "--harness", harness, "--model", "m-1", "--in", "linked", "Do it.",
        ]);
        assert_eq!(run.code, Some(0), "{harness}: {}", run.stderr);
        assert!(repo.linked.join(".env").is_file(), "{harness}");
        assert!(
            call(&repo.sandbox)
                .input
                .contains("Copied from the main checkout: .env."),
            "{harness}"
        );
    }
}

#[test]
fn more_than_twenty_copied_files_shows_first_twenty_and_how_many_more() {
    let repo = Repo::new();
    fs::create_dir_all(repo.main.join("extra")).unwrap();
    for index in 1..=25 {
        fs::write(repo.main.join(format!("extra/f{index:02}.txt")), "x\n").unwrap();
    }
    fs::write(repo.main.join(".worktreeinclude"), "extra/*\n").unwrap();

    let first = prompt("codex", ID, repo.linked.to_str().unwrap());
    let told = send(&repo.sandbox, "codex", &first).unwrap();
    assert!(told.contains("extra/f01.txt"), "{told}");
    assert!(told.contains("extra/f20.txt, and 5 more."), "{told}");
    assert!(!told.contains("extra/f21.txt"), "{told}");
}

#[test]
fn a_copy_failure_never_blocks_a_hook_or_a_worker_and_never_leaks_values() {
    // Hook: read-only linked worktree prevents creating `.env`.
    let repo = Repo::new();
    fs::write(repo.main.join(".env"), "PRIVATE_VALUE=998877\n").unwrap();
    fs::set_permissions(&repo.linked, fs::Permissions::from_mode(0o555)).unwrap();

    let first = prompt("codex", ID, repo.linked.to_str().unwrap());
    let told = send(&repo.sandbox, "codex", &first).unwrap();
    fs::set_permissions(&repo.linked, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        told.contains("Could not copy from the main checkout: .env ("),
        "{told}"
    );
    assert!(!told.contains("998877"), "{told}");

    // Worker: unreadable `.env` in main checkout still lets the worker start and report ANSWER.
    let repo = Repo::new();
    let env_path = repo.main.join(".env");
    fs::write(&env_path, "PRIVATE_VALUE=998877\n").unwrap();
    fs::set_permissions(&env_path, fs::Permissions::from_mode(0o000)).unwrap();
    install(&repo.sandbox, "codex", &print(WORKERS[1].2));

    let run = repo.sandbox.ork(&[
        "run", "--harness", "codex", "--model", "m-1", "--in", "linked", "Fix it.",
    ]);
    fs::set_permissions(&env_path, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), "ANSWER\n"));
    let input = call(&repo.sandbox).input;
    assert!(
        input.contains("Could not copy from the main checkout: .env ("),
        "{input}"
    );
    assert!(!input.contains("998877"), "{input}");
}

#[test]
fn ork_run_ignores_inherited_git_dir_and_index_file_from_another_repository() {
    let repo = Repo::new();
    let git = system_git();

    // Another repository whose exclude rules and index differ from `repo.main`.
    let other = repo.sandbox.path("other-repo");
    fs::create_dir_all(&other).unwrap();
    git_in(&repo.sandbox, &git, &other, &["init", "-q"]);
    git_in(
        &repo.sandbox,
        &git,
        &other,
        &["config", "user.name", "Other"],
    );
    git_in(
        &repo.sandbox,
        &git,
        &other,
        &["config", "user.email", "other@example.invalid"],
    );
    fs::write(other.join("tracked.txt"), "stay\n").unwrap();
    git_in(&repo.sandbox, &git, &other, &["add", "tracked.txt"]);
    git_in(
        &repo.sandbox,
        &git,
        &other,
        &["commit", "-qm", "chore: other"],
    );
    fs::write(other.join(".git/info/exclude"), "!.env\n").unwrap();
    let other_git = other.join(".git");
    let other_index = other_git.join("index");
    let config_before = fs::read(other_git.join("config")).unwrap();
    let index_before = fs::read(&other_index).unwrap();
    let head_before = fs::read(other_git.join("HEAD")).unwrap();

    // Force-track `.env.tracked` in `repo.main` (absent from `other_index`) and delete it in `linked`.
    fs::write(repo.main.join(".env.tracked"), "TRACKED=1\n").unwrap();
    git_in(
        &repo.sandbox,
        &git,
        &repo.main,
        &["add", "-f", ".env.tracked"],
    );
    git_in(
        &repo.sandbox,
        &git,
        &repo.main,
        &["commit", "-qm", "chore: tracked env"],
    );
    let _ = fs::remove_file(repo.linked.join(".env.tracked"));

    fs::write(repo.main.join(".env"), "PORT=7000\n").unwrap();
    fs::create_dir_all(repo.main.join("config")).unwrap();
    fs::write(repo.main.join("config/app.local.json"), "{\"ok\":1}\n").unwrap();
    fs::write(repo.main.join(".worktreeinclude"), "config/*.local.json\n").unwrap();

    install(&repo.sandbox, "codex", &print(WORKERS[1].2));
    let run = repo
        .sandbox
        .prepare(&[
            "run", "--harness", "codex", "--model", "m-1", "--in", "linked", "Work.",
        ])
        .env("GIT_DIR", &other_git)
        .env("GIT_INDEX_FILE", &other_index)
        .run();
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), "ANSWER\n"));
    assert_eq!(
        fs::read_to_string(repo.linked.join(".env")).unwrap(),
        "PORT=7000\n"
    );
    assert_eq!(
        fs::read_to_string(repo.linked.join("config/app.local.json")).unwrap(),
        "{\"ok\":1}\n"
    );
    assert!(!repo.linked.join(".env.tracked").exists());
    assert!(
        call(&repo.sandbox)
            .input
            .contains("Copied from the main checkout: .env, config/app.local.json.")
    );

    // The other repository was left completely untouched.
    assert_eq!(fs::read(other_git.join("config")).unwrap(), config_before);
    assert_eq!(fs::read(&other_index).unwrap(), index_before);
    assert_eq!(fs::read(other_git.join("HEAD")).unwrap(), head_before);
    assert!(!other_git.join("worktrees").exists());
}

fn assert_only_guide(text: Option<String>) {
    let text = text.expect("first prompt includes the guide");
    assert!(!text.contains("main checkout"), "{text}");
}

#[test]
fn clear_take_over_does_not_recopy_removed_files_and_keeps_an_untold_note() {
    let repo = Repo::new();
    let linked = repo.linked.to_str().unwrap();
    fs::write(repo.main.join(".env"), "PORT=4100\n").unwrap();
    fs::write(repo.main.join(".env.local"), "LOCAL=1\n").unwrap();
    let cc = |id: &str, name: &str, key: &str, val: &str| {
        let extra = json!({ key: val, "cwd": linked });
        send(&repo.sandbox, "claude-code", &event(name, id, extra))
    };
    let ask = |id: &str| {
        let msg = prompt("claude-code", id, linked);
        send(&repo.sandbox, "claude-code", &msg)
    };

    // Session opens and copies files, then the user removes `.env.local` and clears before prompting.
    assert_eq!(cc("old", "SessionStart", "source", "startup"), None);
    fs::remove_file(repo.linked.join(".env.local")).unwrap();
    fs::write(repo.main.join(".env.extra"), "EXTRA=1\n").unwrap();
    cc("old", "SessionEnd", "reason", "clear");
    assert_eq!(cc("new", "SessionStart", "source", "clear"), None);
    assert!(!repo.linked.join(".env.local").exists());
    assert!(!repo.linked.join(".env.extra").exists());

    // The untold note from `old` reaches `new` once on its first prompt.
    let first_new = ask("new").unwrap();
    let (copied, _) = first_new.split_once("\n\n").expect("the guide follows");
    assert_eq!(copied, "Copied from the main checkout: .env, .env.local.");
    assert_eq!(ask("new"), None);

    // Clearing again after the note was told neither re-copies a removed file nor repeats the note.
    fs::remove_file(repo.linked.join(".env")).unwrap();
    cc("new", "SessionEnd", "reason", "clear");
    assert_eq!(cc("newer", "SessionStart", "source", "clear"), None);
    assert_only_guide(ask("newer"));
    assert_eq!(ask("newer"), None);
    assert!(!repo.linked.join(".env").exists());

    // Codex does the same when `SessionStart` (`source: "clear"`) takes over an idle session.
    let codex = Repo::new();
    let cl = codex.linked.to_str().unwrap();
    fs::write(codex.main.join(".env"), "PORT=4200\n").unwrap();
    let first = send(&codex.sandbox, "codex", &prompt("codex", "old", cl)).unwrap();
    assert!(first.contains("Copied from the main checkout: .env."));
    let stop = event("Stop", "old", json!({ "cwd": cl }));
    send(&codex.sandbox, "codex", &stop);
    fs::remove_file(codex.linked.join(".env")).unwrap();
    let clear = event(
        "SessionStart",
        "new",
        json!({ "source": "clear", "cwd": cl }),
    );
    assert_eq!(send(&codex.sandbox, "codex", &clear), None);
    let next = prompt("codex", "new", cl);
    assert_only_guide(send(&codex.sandbox, "codex", &next));
    assert_eq!(send(&codex.sandbox, "codex", &next), None);
    assert!(!codex.linked.join(".env").exists());
}

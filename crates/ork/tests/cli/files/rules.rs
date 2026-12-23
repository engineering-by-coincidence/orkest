//! File-selection, safety, limit, concurrency and repository-boundary rules.

use std::fs::{self, File};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::json;

use super::{ID, Repo, git_in, system_git};
use crate::harness::{prompt, send};
use crate::support::Sandbox;
use crate::worker::{WORKERS, call, install, print};

fn first_paragraph(text: &str) -> &str {
    text.split_once("\n\n").map_or(text, |(first, _)| first)
}

#[test]
fn matches_root_ignored_dotenv_and_worktreeinclude_with_exceptions_from_subdirectory() {
    let repo = Repo::new();
    fs::write(
        repo.main.join(".gitignore"),
        ".env\n.env.*\n.envrc\n!.env.example\n!.env.unignored\nconfig/*.local.json\nnested/\n",
    )
    .unwrap();
    fs::write(repo.main.join(".env"), "A=1\n").unwrap();
    fs::write(repo.main.join(".env.local"), "B=2\n").unwrap();
    fs::write(repo.main.join(".envrc"), "C=3\n").unwrap();
    fs::write(repo.main.join(".env.unignored"), "NO=1\n").unwrap();

    // Even if a tracked `.env.example` was removed in the linked worktree, Git does not ignore it.
    fs::remove_file(repo.linked.join(".env.example")).unwrap();

    // A nested `.env` is not copied unless `.worktreeinclude` names it.
    fs::create_dir_all(repo.main.join("nested")).unwrap();
    fs::write(repo.main.join("nested/.env"), "NESTED=1\n").unwrap();
    fs::write(repo.main.join("nested/keep.txt"), "KEEP=1\n").unwrap();
    fs::write(repo.main.join("nested/drop.txt"), "DROP=1\n").unwrap();

    fs::create_dir_all(repo.main.join("config")).unwrap();
    fs::write(repo.main.join("config/app.local.json"), "{}\n").unwrap();
    fs::write(repo.main.join("config/skip.local.json"), "{}\n").unwrap();
    fs::write(repo.main.join("config/unignored.txt"), "plain\n").unwrap();

    fs::write(
        repo.main.join(".worktreeinclude"),
        "config/*\n!config/skip.local.json\nnested/*.txt\n!nested/drop.txt\n.gitignore\n",
    )
    .unwrap();

    let subdir = repo.linked.join("src/deep");
    fs::create_dir_all(&subdir).unwrap();
    let told = send(
        &repo.sandbox,
        "codex",
        &prompt("codex", ID, subdir.to_str().unwrap()),
    )
    .unwrap();
    assert_eq!(
        first_paragraph(&told),
        "Copied from the main checkout: .env, .env.local, .envrc, config/app.local.json, \
         nested/keep.txt."
    );
    assert!(!repo.linked.join(".env.example").exists());
    assert!(!repo.linked.join(".env.unignored").exists());
    assert!(!repo.linked.join("nested/.env").exists());
    assert!(!repo.linked.join("nested/drop.txt").exists());
    assert!(!repo.linked.join("config/skip.local.json").exists());
    assert!(!repo.linked.join("config/unignored.txt").exists());
}

#[test]
fn preserves_existing_files_empty_files_and_dangling_links_and_sets_private_modes() {
    let repo = Repo::new();
    // Source has broad permissions; the copy must still get 0600 and new directories 0700.
    fs::write(repo.main.join(".env"), "MAIN=1\n").unwrap();
    fs::set_permissions(repo.main.join(".env"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(repo.main.join(".env.kept"), "MAIN=2\n").unwrap();
    fs::write(repo.main.join(".env.empty"), "MAIN=3\n").unwrap();
    fs::write(repo.main.join(".env.dangling"), "MAIN=4\n").unwrap();
    fs::create_dir_all(repo.main.join("extra/sub")).unwrap();
    fs::write(repo.main.join("extra/sub/data.bin"), "DATA\n").unwrap();
    fs::write(repo.main.join(".worktreeinclude"), "extra/**\n").unwrap();

    fs::write(repo.linked.join(".env.kept"), "LOCAL=2\n").unwrap();
    fs::write(repo.linked.join(".env.empty"), "").unwrap();
    symlink(
        repo.sandbox.path("missing-target"),
        repo.linked.join(".env.dangling"),
    )
    .unwrap();

    let told = send(
        &repo.sandbox,
        "codex",
        &prompt("codex", ID, repo.linked.to_str().unwrap()),
    )
    .unwrap();
    assert_eq!(
        first_paragraph(&told),
        "Copied from the main checkout: .env, extra/sub/data.bin."
    );
    assert_eq!(
        fs::read_to_string(repo.linked.join(".env.kept")).unwrap(),
        "LOCAL=2\n"
    );
    assert_eq!(
        fs::read_to_string(repo.linked.join(".env.empty")).unwrap(),
        ""
    );
    assert!(
        fs::symlink_metadata(repo.linked.join(".env.dangling"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    for file in [".env", "extra/sub/data.bin"] {
        let mode = fs::metadata(repo.linked.join(file))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "{file}: {mode:o}");
    }
    for dir in ["extra", "extra/sub"] {
        let mode = fs::metadata(repo.linked.join(dir))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700, "{dir}: {mode:o}");
    }
}

#[test]
fn leaves_out_links_non_regular_files_and_directories_leading_outside_worktree() {
    let repo = Repo::new();
    let outside = repo.sandbox.path("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret.txt"), "OUTSIDE\n").unwrap();

    fs::write(repo.main.join(".env"), "OK=1\n").unwrap();
    symlink(outside.join("secret.txt"), repo.main.join(".env.symlink")).unwrap();
    symlink(repo.main.join(".env"), repo.main.join(".env.internal_link")).unwrap();
    let fifo = repo.main.join(".env.pipe");
    let mkfifo = repo
        .sandbox
        .program("/usr/bin/mkfifo", &[fifo.to_str().unwrap()])
        .run();
    assert_eq!(mkfifo.code, Some(0), "{}", mkfifo.stderr);

    fs::create_dir_all(repo.main.join("extra/deep")).unwrap();
    fs::write(repo.main.join("extra/deep/escape.txt"), "NOPE\n").unwrap();
    symlink(outside.join("secret.txt"), repo.main.join("extra/link.txt")).unwrap();
    fs::write(repo.main.join(".worktreeinclude"), "extra/**\n").unwrap();

    // In the linked worktree, `extra` is a symlink leading out of the worktree.
    symlink(&outside, repo.linked.join("extra")).unwrap();

    let told = send(
        &repo.sandbox,
        "codex",
        &prompt("codex", ID, repo.linked.to_str().unwrap()),
    )
    .unwrap();
    assert_eq!(
        first_paragraph(&told),
        "Copied from the main checkout: .env."
    );
    assert!(!repo.linked.join(".env.symlink").exists());
    assert!(!repo.linked.join(".env.internal_link").exists());
    assert!(!repo.linked.join(".env.pipe").exists());
    assert!(!outside.join("deep").exists());
    assert!(!outside.join("link.txt").exists());
}

#[test]
fn two_agents_starting_at_once_never_overwrite_or_see_half_a_file() {
    let repo = Repo::new();
    let content = "KEY=0123456789abcdef\n".repeat(8192);
    fs::write(repo.main.join(".env"), &content).unwrap();
    fs::write(repo.main.join(".env.local"), &content).unwrap();

    let starts: Vec<_> = (0..6)
        .map(|index| {
            let event = prompt(
                "codex",
                &format!("s-{index}"),
                repo.linked.to_str().unwrap(),
            );
            repo.sandbox
                .prepare(&["hook", "codex"])
                .input(&event.to_string())
                .start()
        })
        .collect();
    let outputs: Vec<String> = starts.into_iter().map(|run| run.finish().stdout).collect();

    assert_eq!(
        fs::read_to_string(repo.linked.join(".env")).unwrap(),
        content
    );
    assert_eq!(
        fs::read_to_string(repo.linked.join(".env.local")).unwrap(),
        content
    );
    // Across all racing hooks, each file was created and reported at most once, and no temp file stays.
    let env_claims = outputs.iter().filter(|out| out.contains(".env")).count();
    assert!((1..=2).contains(&env_claims), "{outputs:?}");
    for entry in fs::read_dir(&repo.linked).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(!name.starts_with(".ork-"), "leftover temp file: {name}");
    }
}

#[test]
fn file_count_and_byte_limits_and_git_failures_still_copy_dotenv_and_explain_why() {
    // 1. More than 200 files together.
    let repo = Repo::new();
    fs::write(repo.main.join(".env"), "ENV=1\n").unwrap();
    fs::create_dir_all(repo.main.join("extra")).unwrap();
    for index in 0..200 {
        fs::write(repo.main.join(format!("extra/{index:03}.txt")), "x").unwrap();
    }
    fs::write(repo.main.join(".worktreeinclude"), "extra/*\n").unwrap();
    let told = send(
        &repo.sandbox,
        "codex",
        &prompt("codex", ID, repo.linked.to_str().unwrap()),
    )
    .unwrap();
    assert_eq!(
        first_paragraph(&told),
        "Copied from the main checkout: .env. The rest was left out: more than 200 files."
    );
    assert!(repo.linked.join(".env").is_file());
    assert!(!repo.linked.join("extra").exists());

    // 2. More than 50 MB together.
    let repo = Repo::new();
    fs::write(repo.main.join(".env"), "ENV=1\n").unwrap();
    fs::create_dir_all(repo.main.join("extra")).unwrap();
    let huge = File::create(repo.main.join("extra/huge.bin")).unwrap();
    huge.set_len(50 * 1024 * 1024 + 1).unwrap();
    fs::write(repo.main.join(".worktreeinclude"), "extra/*\n").unwrap();
    let told = send(
        &repo.sandbox,
        "codex",
        &prompt("codex", ID, repo.linked.to_str().unwrap()),
    )
    .unwrap();
    assert_eq!(
        first_paragraph(&told),
        "Copied from the main checkout: .env. The rest was left out: more than 50 MB together."
    );
    assert!(repo.linked.join(".env").is_file());
    assert!(!repo.linked.join("extra/huge.bin").exists());

    // 3. Git exits with an error (tested via `ork run` as well).
    let repo = Repo::new();
    fs::write(repo.main.join(".env"), "ENV=1\n").unwrap();
    fs::create_dir_all(repo.main.join("extra")).unwrap();
    fs::write(repo.main.join("extra/a.txt"), "a").unwrap();
    fs::write(repo.main.join(".worktreeinclude"), "extra/*\n").unwrap();
    fs::remove_file(repo.sandbox.path("bin/git")).unwrap();
    repo.sandbox
        .script("bin/git", "echo 'fatal: index broken' >&2\nexit 128");
    install(&repo.sandbox, "codex", &print(WORKERS[1].2));
    let run = repo.sandbox.ork(&[
        "run", "--harness", "codex", "--model", "m-1", "--in", "linked", "Work.",
    ]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(
        fs::read_to_string(repo.linked.join(".env")).unwrap(),
        "ENV=1\n"
    );
    assert!(!repo.linked.join("extra/a.txt").exists());
    let input = call(&repo.sandbox).input;
    assert!(
        input.contains(
            "Copied from the main checkout: .env. The rest was left out: git failed (fatal: index broken)."
        ),
        "{input}"
    );

    // 4. Git missing from PATH altogether still copies `.env` and explains why `.worktreeinclude` was skipped.
    let repo = Repo::new();
    fs::write(repo.main.join(".env"), "ENV=1\n").unwrap();
    fs::write(repo.main.join(".worktreeinclude"), "extra/*\n").unwrap();
    fs::remove_file(repo.sandbox.path("bin/git")).unwrap();
    let told = send(
        &repo.sandbox,
        "codex",
        &prompt("codex", ID, repo.linked.to_str().unwrap()),
    )
    .unwrap();
    assert_eq!(
        first_paragraph(&told),
        "Copied from the main checkout: .env. The rest was left out: git failed (git is not on PATH)."
    );
    assert_eq!(
        fs::read_to_string(repo.linked.join(".env")).unwrap(),
        "ENV=1\n"
    );
}

#[test]
fn git_hanging_beyond_ten_seconds_is_stopped_and_dotenv_is_still_copied() {
    let repo = Repo::new();
    fs::write(repo.main.join(".env"), "ENV=1\n").unwrap();
    fs::create_dir_all(repo.main.join("extra")).unwrap();
    fs::write(repo.main.join("extra/a.txt"), "a").unwrap();
    fs::write(repo.main.join(".worktreeinclude"), "extra/*\n").unwrap();
    fs::remove_file(repo.sandbox.path("bin/git")).unwrap();
    repo.sandbox.script("bin/git", "/bin/sleep 30");

    let event = prompt("codex", ID, repo.linked.to_str().unwrap());
    let started = Instant::now();
    let running = repo
        .sandbox
        .prepare(&["hook", "codex"])
        .input(&event.to_string())
        .start();
    // Give ork part of its 10-second Git budget before starting support::Running::finish's 10-second wait.
    sleep(Duration::from_secs(3));
    let run = running.finish();
    let elapsed = started.elapsed();

    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        (Duration::from_secs(9)..Duration::from_secs(15)).contains(&elapsed),
        "unexpected elapsed: {elapsed:?}"
    );
    assert_eq!(
        fs::read_to_string(repo.linked.join(".env")).unwrap(),
        "ENV=1\n"
    );
    assert!(!repo.linked.join("extra/a.txt").exists());
    assert!(
        run.stdout.contains(
            "Copied from the main checkout: .env. The rest was left out: git did not finish within 10 seconds."
        ),
        "{}",
        run.stdout
    );
}

fn init_with_commit(sandbox: &Sandbox, git: &Path, repo: &Path) {
    fs::create_dir_all(repo).expect("repo directory can be created");
    git_in(sandbox, git, repo, &["init", "-q"]);
    git_in(sandbox, git, repo, &["config", "user.name", "Tester"]);
    git_in(
        sandbox,
        git,
        repo,
        &["config", "user.email", "tester@example.invalid"],
    );
    fs::write(repo.join("README.md"), "hi\n").expect("README can be written");
    git_in(sandbox, git, repo, &["add", "README.md"]);
    git_in(sandbox, git, repo, &["commit", "-qm", "chore: init"]);
}

fn non_linked_places(sandbox: &Sandbox) -> [PathBuf; 5] {
    let git = system_git();
    let (main, sub_origin) = (sandbox.path("main"), sandbox.path("sub-origin"));
    let (bare, bare_wt, outside) = (
        sandbox.path("bare.git"),
        sandbox.path("bare-wt"),
        sandbox.path("outside"),
    );
    fs::create_dir_all(&outside).expect("outside directory can be created");
    init_with_commit(sandbox, &git, &main);
    init_with_commit(sandbox, &git, &sub_origin);
    let sub_str = sub_origin.to_str().expect("sub_origin path is UTF-8");
    git_in(
        sandbox,
        &git,
        &main,
        &[
            "-c", "protocol.file.allow=always", "submodule", "add", "-q", sub_str, "sub",
        ],
    );
    git_in(sandbox, &git, &main, &["commit", "-qm", "chore: add sub"]);
    fs::write(main.join(".env"), "MAIN=1\n").expect("main .env can be written");
    fs::write(main.join(".worktreeinclude"), "*\n").expect(".worktreeinclude can be written");
    fs::write(main.join("sub/.env"), "SUB=1\n").expect("submodule .env can be written");

    let main_str = main.to_str().expect("main path is UTF-8");
    let bare_str = bare.to_str().expect("bare path is UTF-8");
    let bare_wt_str = bare_wt.to_str().expect("bare_wt path is UTF-8");
    git_in(
        sandbox,
        &git,
        &outside,
        &["clone", "-q", "--bare", main_str, bare_str],
    );
    git_in(
        sandbox,
        &git,
        &bare,
        &["worktree", "add", "-q", "-b", "from-bare", bare_wt_str],
    );
    [main.clone(), main.join("sub"), bare, bare_wt, outside]
}

#[test]
fn main_worktree_bare_repository_submodule_and_outside_spawn_no_git_process() {
    let sandbox = Sandbox::new();
    let places = non_linked_places(&sandbox);
    let marker = sandbox.path("git-was-called");
    sandbox.script(
        "bin/git",
        &format!("echo called >> '{}'\nexit 99", marker.display()),
    );
    install(&sandbox, "codex", &print(WORKERS[1].2));

    for (index, place) in places.into_iter().enumerate() {
        let place_str = place.to_str().unwrap();
        let event = json!({
            "hook_event_name": "UserPromptSubmit",
            "session_id": format!("place-{index}"),
            "cwd": place_str,
        });
        let told = send(&sandbox, "codex", &event).unwrap();
        assert!(
            !told.contains("main checkout"),
            "hook in {place_str}: {told}"
        );
        let run = sandbox.ork(&[
            "run", "--harness", "codex", "--model", "m-1", "--in", place_str, "Check.",
        ]);
        assert_eq!(run.code, Some(0), "{place_str}: {}", run.stderr);
        assert!(
            !call(&sandbox).input.contains("main checkout"),
            "{place_str}"
        );
    }
    assert!(
        !marker.exists(),
        "git must not be spawned in any of these places"
    );
}

use std::fs::{self, File};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

use super::{LeftOut, MAX_BYTES, MAX_FILES, Report, populate, populate_within};

static NEXT: AtomicU32 = AtomicU32::new(0);

struct Fixture {
    root: PathBuf,
    git: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let name = format!(
            "ork-worktree-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().join(name);
        fs::create_dir_all(&root).unwrap();
        let git = [
            "/opt/homebrew/bin/git", "/usr/local/bin/git", "/usr/bin/git",
        ]
        .into_iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
        .unwrap();
        Self { root, git }
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "scrubs inherited GIT_* variables so fixture git calls never touch an outer repository"
    )]
    fn git_command(&self, directory: &Path, arguments: &[&str]) -> Command {
        let mut command = Command::new(&self.git);
        command
            .args(arguments)
            .current_dir(directory)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for (name, _) in std::env::vars_os() {
            if name.as_encoded_bytes().starts_with(b"GIT_") {
                command.env_remove(name);
            }
        }
        command
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null");
        command
    }

    fn git(&self, directory: &Path, arguments: &[&str]) {
        let output = self.git_command(directory, arguments).output().unwrap();
        assert!(output.status.success(), "git {arguments:?} failed");
    }

    fn repo_with_worktree(&self) -> (PathBuf, PathBuf) {
        let main = self.root.join("main");
        let linked = self.root.join("linked");
        fs::create_dir_all(&main).unwrap();
        self.git(&main, &["init", "-q"]);
        self.git(&main, &["config", "user.name", "Tester"]);
        self.git(&main, &["config", "user.email", "tester@example.invalid"]);
        fs::write(
            main.join(".gitignore"),
            ".env\n.env.*\n!.env.example\nconfig/*.local.json\n",
        )
        .unwrap();
        fs::write(main.join(".env.example"), "PORT=3000\n").unwrap();
        self.git(&main, &["add", ".gitignore", ".env.example"]);
        self.git(&main, &["commit", "-qm", "chore: initial"]);
        self.git(
            &main,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "topic",
                linked.to_str().unwrap(),
            ],
        );
        (main, linked)
    }

    fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.root.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn copies_ignored_dotenv_and_worktreeinclude_with_private_modes() {
    let fixture = Fixture::new();
    let (main, linked) = fixture.repo_with_worktree();
    fs::write(main.join(".env"), "SECRET=1\n").unwrap();
    fs::write(main.join(".env.local"), "SECRET=2\n").unwrap();
    fs::write(main.join(".env.unignored"), "PLAIN=1\n").unwrap();
    // Negate .env.unignored in .gitignore so check-ignore excludes it.
    fs::write(
        main.join(".gitignore"),
        ".env\n.env.*\n!.env.example\n!.env.unignored\nconfig/*.local.json\n",
    )
    .unwrap();
    fs::create_dir_all(main.join("config")).unwrap();
    fs::write(main.join("config/app.local.json"), "{\"ok\":true}\n").unwrap();
    fs::write(main.join("config/skip.local.json"), "{\"skip\":true}\n").unwrap();
    fs::write(main.join("config/plain.txt"), "not ignored\n").unwrap();
    fs::write(
        main.join(".worktreeinclude"),
        "config/*\n!config/skip.local.json\n.env.example\n",
    )
    .unwrap();

    let report = populate(&linked, Some(&fixture.git));
    assert_eq!(
        report,
        Report {
            copied: vec![
                ".env".to_owned(),
                ".env.local".to_owned(),
                "config/app.local.json".to_owned(),
            ],
            left_out: None,
            failed: Vec::new(),
        }
    );
    assert_eq!(
        fs::read_to_string(linked.join(".env")).unwrap(),
        "SECRET=1\n"
    );
    assert!(!linked.join(".env.unignored").exists());
    assert!(!linked.join("config/skip.local.json").exists());
    assert!(!linked.join("config/plain.txt").exists());
    assert_eq!(
        fs::metadata(linked.join(".env"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(
        fs::metadata(linked.join("config"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
}

#[test]
fn never_overwrites_existing_files_or_dangling_links_and_skips_links() {
    let fixture = Fixture::new();
    let (main, linked) = fixture.repo_with_worktree();
    let outside = fixture.root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret"), "outside").unwrap();

    fs::write(main.join(".env"), "FROM_MAIN=1\n").unwrap();
    fs::write(main.join(".env.empty"), "NON_EMPTY=1\n").unwrap();
    fs::write(main.join(".env.dangling"), "REAL=1\n").unwrap();
    symlink(outside.join("secret"), main.join(".env.link")).unwrap();
    fs::create_dir_all(main.join("out")).unwrap();
    fs::write(main.join("out/file.local.json"), "{}\n").unwrap();
    fs::write(main.join(".gitignore"), ".env*\nout/\n").unwrap();
    fs::write(main.join(".worktreeinclude"), "out/**\n").unwrap();

    fs::write(linked.join(".env.empty"), "").unwrap();
    symlink(fixture.root.join("nowhere"), linked.join(".env.dangling")).unwrap();
    symlink(&outside, linked.join("out")).unwrap();

    let report = populate(&linked, Some(&fixture.git));
    assert_eq!(report.copied, [".env"]);
    assert_eq!(fs::read_to_string(linked.join(".env.empty")).unwrap(), "");
    assert!(
        fs::symlink_metadata(linked.join(".env.dangling"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(!linked.join(".env.link").exists());
    assert!(!outside.join("file.local.json").exists());
}

#[test]
fn timeout_and_limits_still_copy_dotenv_files() {
    let fixture = Fixture::new();
    let (main, linked) = fixture.repo_with_worktree();
    fs::write(main.join(".env"), "A=1\n").unwrap();
    fs::write(main.join(".worktreeinclude"), "extra/*\n").unwrap();
    let slow_git = fixture.script("slow-git", "/bin/sleep 5");

    let report = populate_within(&linked, Some(&slow_git), Duration::from_millis(80));
    assert_eq!(report.copied, [".env"]);
    assert_eq!(report.left_out, Some(LeftOut::GitTimedOut));

    // Fresh linked worktree with more than MAX_FILES in .worktreeinclude.
    let linked_many = fixture.root.join("linked-many");
    fixture.git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "many",
            linked_many.to_str().unwrap(),
        ],
    );
    fs::write(main.join(".gitignore"), ".env\nextra/\n").unwrap();
    fs::create_dir_all(main.join("extra")).unwrap();
    for index in 0..=MAX_FILES {
        fs::write(main.join(format!("extra/{index:03}.txt")), "x").unwrap();
    }
    let report = populate(&linked_many, Some(&fixture.git));
    assert_eq!(report.copied, [".env"]);
    assert_eq!(
        report.left_out,
        Some(LeftOut::TooManyFiles { limit: MAX_FILES })
    );
    assert!(!linked_many.join("extra").exists());

    // Fresh linked worktree exceeding MAX_BYTES via a sparse file.
    let linked_big = fixture.root.join("linked-big");
    fixture.git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "big",
            linked_big.to_str().unwrap(),
        ],
    );
    fs::remove_dir_all(main.join("extra")).unwrap();
    fs::create_dir_all(main.join("extra")).unwrap();
    let big = File::create(main.join("extra/huge.bin")).unwrap();
    big.set_len(MAX_BYTES + 1).unwrap();
    let report = populate(&linked_big, Some(&fixture.git));
    assert_eq!(report.copied, [".env"]);
    assert_eq!(
        report.left_out,
        Some(LeftOut::TooLarge { limit: MAX_BYTES })
    );
    assert!(!linked_big.join("extra/huge.bin").exists());
}

#[test]
fn concurrent_callers_copy_each_file_once_and_whole() {
    let fixture = Fixture::new();
    let (main, linked) = fixture.repo_with_worktree();
    let payload = "LINE=1234567890\n".repeat(4096);
    fs::write(main.join(".env"), &payload).unwrap();

    let results: Vec<Report> = thread::scope(|scope| {
        let handles: Vec<_> = (0..6)
            .map(|_| scope.spawn(|| populate(&linked, Some(&fixture.git))))
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect()
    });
    let winners = results.iter().filter(|r| r.copied == [".env"]).count();
    assert_eq!(winners, 1, "{results:?}");
    assert!(
        results
            .iter()
            .all(|r| r.failed.is_empty() && r.left_out.is_none())
    );
    assert_eq!(fs::read_to_string(linked.join(".env")).unwrap(), payload);
}

#[test]
fn git_lists_no_variable_of_a_repository_that_is_missing_here() {
    let fixture = Fixture::new();
    let output = fixture
        .git_command(&fixture.root, &["rev-parse", "--local-env-vars"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    // Another version of git may list fewer.
    let is_missing = |name: &&str| !crate::git::LOCAL_ENV_VARS.contains(name);
    let missing: Vec<&str> = text.lines().filter(is_missing).collect();
    assert_eq!(missing, Vec::<&str>::new());
    assert!(text.lines().any(|name| name == "GIT_DIR"), "{text}");
}

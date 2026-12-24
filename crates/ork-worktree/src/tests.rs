use std::ffi::OsStr;
use std::fs::{self, File};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use super::copy::{CopyOutcome, Targets, copy_into_dir, ensure_parent};
use super::{Failure, LeftOut, MAX_BYTES, MAX_FILES, Report, execute, populate, populate_within};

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

    fn add_worktree(&self, main: &Path, branch: &str, name: &str) -> PathBuf {
        let linked = self.root.join(name);
        self.git(
            main,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                branch,
                linked.to_str().unwrap(),
            ],
        );
        linked
    }

    fn repo_with_worktree(&self) -> (PathBuf, PathBuf) {
        let main = self.root.join("main");
        fs::create_dir_all(&main).unwrap();
        self.git(&main, &["init", "-q"]);
        self.git(&main, &["config", "user.name", "Tester"]);
        self.git(&main, &["config", "user.email", "tester@example.invalid"]);
        fs::write(
            main.join(".gitignore"),
            ".env\n.env.*\n!.env.example\nconfig/*.local.json\nextra/\n",
        )
        .unwrap();
        fs::write(main.join(".env.example"), "PORT=3000\n").unwrap();
        self.git(&main, &["add", ".gitignore", ".env.example"]);
        self.git(&main, &["commit", "-qm", "chore: initial"]);
        let linked = self.add_worktree(&main, "topic", "linked");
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
fn timeout_copies_nothing_while_limits_still_put_dotenv_first() {
    let fixture = Fixture::new();
    let (main, linked) = fixture.repo_with_worktree();
    fs::write(main.join(".env"), "A=1\n").unwrap();
    fs::write(main.join(".worktreeinclude"), "extra/*\n").unwrap();
    let slow_git = fixture.script("slow-git", "/bin/sleep 5");

    let report = populate_within(&linked, Some(&slow_git), Duration::from_millis(80));
    assert_eq!(report.copied, Vec::<String>::new());
    assert_eq!(report.left_out, Some(LeftOut::GitTimedOut));
    assert!(!linked.join(".env").exists());

    let linked_many = fixture.add_worktree(&main, "many", "linked-many");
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

    let linked_big = fixture.add_worktree(&main, "big", "linked-big");
    fs::remove_dir_all(main.join("extra")).unwrap();
    fs::create_dir_all(main.join("extra")).unwrap();
    File::create(main.join("extra/huge.bin"))
        .unwrap()
        .set_len(MAX_BYTES + 1)
        .unwrap();
    let report = populate(&linked_big, Some(&fixture.git));
    assert_eq!(report.copied, [".env"]);
    assert_eq!(
        report.left_out,
        Some(LeftOut::TooLarge { limit: MAX_BYTES })
    );
    assert!(!linked_big.join("extra/huge.bin").exists());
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
    let is_missing = |name: &&str| !crate::git::LOCAL_ENV_VARS.contains(name);
    let missing: Vec<&str> = text.lines().filter(is_missing).collect();
    assert_eq!(missing, Vec::<&str>::new());
    assert!(text.lines().any(|name| name == "GIT_DIR"), "{text}");
}

#[test]
fn skips_another_filesystem_with_a_reason() {
    let fixture = Fixture::new();
    let (main, linked) = fixture.repo_with_worktree();
    fs::write(main.join(".env"), "SECRET=1\n").unwrap();
    fs::create_dir_all(main.join("mounted")).unwrap();
    fs::write(main.join("mounted/app.local.json"), "{}\n").unwrap();
    let mut cross = Report::default();
    let targets = Targets {
        main: &main,
        worktree: &linked,
        git_dir: Path::new("/dev"),
    };
    let paths = vec![".env".to_owned(), "mounted/app.local.json".to_owned()];
    execute(&targets, paths.clone(), &mut cross);
    assert_eq!(cross.copied, Vec::<String>::new());
    assert!(!linked.join("mounted").exists());
    let expected: Vec<_> = paths
        .into_iter()
        .map(|path| Failure {
            path,
            reason: "on another file system".to_owned(),
        })
        .collect();
    assert_eq!(cross.failed, expected);
}

#[test]
fn a_target_directory_that_is_swapped_or_moved_mid_copy_gets_no_file() {
    for mode in 0..4 {
        let fixture = Fixture::new();
        let (main, linked) = fixture.repo_with_worktree();
        let (outside, rel) = (fixture.root.join("outside"), "config/app.local.json");
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(main.join("config")).unwrap();
        fs::write(main.join(rel), "{\"secret\":true}\n").unwrap();

        let admin = fs::canonicalize(main.join(".git/worktrees/linked")).unwrap();
        let wt = fs::canonicalize(&linked).unwrap();
        let dev = fs::metadata(&admin).unwrap().dev();
        let parent = ensure_parent(&wt, rel, dev).unwrap().unwrap();
        // The last one stays in the worktree, but at a place that Git may not ignore.
        let moved = [outside.join("moved"), wt.join("plain")][usize::from(mode == 3)].clone();
        if mode == 0 {
            fs::remove_dir(wt.join("config")).unwrap();
            symlink(&outside, wt.join("config")).unwrap();
        } else {
            fs::rename(wt.join("config"), &moved).unwrap();
            if mode >= 2 {
                symlink(&moved, wt.join("config")).unwrap();
            }
        }
        let t = Targets {
            main: &main,
            worktree: &wt,
            git_dir: &admin,
        };
        let (src, name) = (
            File::open(main.join(rel)).unwrap(),
            OsStr::new("app.local.json"),
        );
        let res = copy_into_dir(src, &t, &parent, name, MAX_BYTES).unwrap();
        assert_eq!(res, CopyOutcome::Skipped);
        assert!(!outside.join(name).exists() && !moved.join(name).exists());
    }
}

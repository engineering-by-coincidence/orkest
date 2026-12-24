#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::thread;

    use ork_worktree::{LeftOut, Report, populate};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    struct Fixture {
        root: PathBuf,
        git: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "ork-worktree-it-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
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
        fn git(&self, directory: &Path, arguments: &[&str]) {
            let mut command = Command::new(&self.git);
            command
                .args(arguments)
                .current_dir(directory)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            for (name, _) in
                std::env::vars_os().filter(|(n, _)| n.as_encoded_bytes().starts_with(b"GIT_"))
            {
                command.env_remove(name);
            }
            let status = command
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_SYSTEM", "/dev/null")
                .status()
                .unwrap();
            assert!(status.success(), "git {arguments:?} failed");
        }

        fn repo_with_worktree(&self) -> (PathBuf, PathBuf) {
            let (main, linked) = (self.root.join("main"), self.root.join("linked"));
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
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn unregistered_copies_and_dot_git_symlinks_receive_nothing() {
        let fixture = Fixture::new();
        let (main, linked) = fixture.repo_with_worktree();
        fs::write(main.join(".env"), "SECRET=1\n").unwrap();

        let copied = fixture.root.join("copied");
        fs::create_dir_all(&copied).unwrap();
        fs::copy(linked.join(".git"), copied.join(".git")).unwrap();

        let link_to_main = fixture.root.join("link-main");
        fs::create_dir_all(&link_to_main).unwrap();
        symlink(main.join(".git"), link_to_main.join(".git")).unwrap();

        let link_to_wt = fixture.root.join("link-wt");
        fs::create_dir_all(&link_to_wt).unwrap();
        symlink(linked.join(".git"), link_to_wt.join(".git")).unwrap();

        for place in [&copied, &link_to_main, &link_to_wt] {
            assert_eq!(populate(place, Some(&fixture.git)), Report::default());
            assert!(!place.join(".env").exists());
        }
    }

    #[test]
    fn requires_files_to_be_ignored_and_untracked_in_linked_worktree_too() {
        let fixture = Fixture::new();
        let (main, linked) = fixture.repo_with_worktree();

        fs::write(
        linked.join(".gitignore"),
        ".env\n.env.*\n!.env.example\n!.env.open\nconfig/*.local.json\n!config/open.local.json\n",
    )
    .unwrap();
        fs::create_dir_all(linked.join("config")).unwrap();
        fs::write(linked.join(".env.tracked"), "OLD=1\n").unwrap();
        fs::write(linked.join("config/tracked.local.json"), "{}\n").unwrap();
        fixture.git(&linked, &["add", ".gitignore"]);
        fixture.git(
            &linked,
            &["add", "-f", ".env.tracked", "config/tracked.local.json"],
        );
        fixture.git(&linked, &["commit", "-qm", "chore: branch rules"]);
        fs::remove_file(linked.join(".env.tracked")).unwrap();
        fs::remove_file(linked.join("config/tracked.local.json")).unwrap();

        fs::create_dir_all(main.join("config")).unwrap();
        for name in [".env", ".env.open", ".env.tracked"] {
            fs::write(main.join(name), "SECRET=main\n").unwrap();
        }
        for name in [
            "config/app.local.json", "config/open.local.json", "config/tracked.local.json",
        ] {
            fs::write(main.join(name), "{\"secret\":true}\n").unwrap();
        }
        fs::write(main.join(".worktreeinclude"), "config/*.local.json\n").unwrap();

        let report = populate(&linked, Some(&fixture.git));
        assert_eq!(report.copied, [".env", "config/app.local.json"]);
        assert_eq!(report.failed, Vec::new());
        for skipped in [
            ".env.open", ".env.tracked", "config/open.local.json", "config/tracked.local.json",
        ] {
            assert!(!linked.join(skipped).exists(), "{skipped}");
        }
    }

    #[test]
    fn stages_unfinished_copies_inside_worktree_git_dir() {
        let fixture = Fixture::new();
        let (main, linked) = fixture.repo_with_worktree();
        fs::write(main.join(".env"), "SECRET=1\n").unwrap();
        fs::create_dir_all(main.join("config")).unwrap();
        fs::write(main.join("config/app.local.json"), "{}\n").unwrap();
        fs::write(main.join(".worktreeinclude"), "config/*.local.json\n").unwrap();

        let admin = main.join(".git/worktrees/linked");
        fs::set_permissions(&admin, fs::Permissions::from_mode(0o500)).unwrap();
        let blocked = populate(&linked, Some(&fixture.git));
        fs::set_permissions(&admin, fs::Permissions::from_mode(0o700)).unwrap();

        assert_eq!(blocked.copied, Vec::<String>::new());
        assert_eq!(blocked.failed.len(), 2);
        assert!(!linked.join(".env").exists());
        assert!(
            fs::read_dir(&linked)
                .unwrap()
                .filter_map(Result::ok)
                .all(|entry| !entry.file_name().to_string_lossy().starts_with(".ork-"))
        );
    }

    #[test]
    fn copies_ignored_dotenv_and_worktreeinclude_with_private_modes() {
        let fixture = Fixture::new();
        let (main, linked) = fixture.repo_with_worktree();
        fs::write(main.join(".env"), "SECRET=1\n").unwrap();
        fs::write(main.join(".env.local"), "SECRET=2\n").unwrap();
        fs::write(main.join(".env.unignored"), "PLAIN=1\n").unwrap();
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
    fn missing_or_failing_git_in_either_worktree_copies_nothing() {
        let fixture = Fixture::new();
        let (main, linked) = fixture.repo_with_worktree();
        fs::write(main.join(".env"), "SECRET=1\n").unwrap();

        let no_git = populate(&linked, None);
        assert_eq!(no_git.copied, Vec::<String>::new());
        assert_eq!(
            no_git.left_out,
            Some(LeftOut::GitFailed("git is not on PATH".to_owned()))
        );
        assert!(!linked.join(".env").exists());

        let linked_real = fs::canonicalize(&linked).unwrap();
        let wrapper = fixture.root.join("fail-in-linked");
        fs::write(
            &wrapper,
            format!(
                "#!/bin/sh\nif [ \"$PWD\" = '{}' ]; then echo 'fatal: bad worktree' >&2; exit 128; fi\nexec '{}' \"$@\"\n",
                linked_real.display(),
                fixture.git.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();

        let failed_linked = populate(&linked, Some(&wrapper));
        assert_eq!(failed_linked.copied, Vec::<String>::new());
        assert_eq!(
            failed_linked.left_out,
            Some(LeftOut::GitFailed("fatal: bad worktree".to_owned()))
        );
        assert!(!linked.join(".env").exists());
    }
}

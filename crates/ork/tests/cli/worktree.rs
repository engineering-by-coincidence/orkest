//! Where linked worktrees go, which ones ork removes, and what it says about the others.

use std::fs::{self, File};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use crate::files::{Repo, git_in, system_git};
use crate::harness::{HARNESSES, command, event, prompt, send};
use crate::support::{Run, Sandbox, wait_until};

const ID: &str = "7f14ca18-174c-45d7-b58a-4d75b91a9110";

/// A repository with a remote, whose linked worktree elsewhere nobody has used for days.
struct Site(Repo);

impl Site {
    fn new() -> Self {
        let site = Self(Repo::new());
        let lsof = Path::new("/usr/sbin/lsof");
        if lsof.exists() {
            symlink(lsof, site.sandbox().path("bin/lsof")).expect("lsof can be linked");
        }
        let origin = site.sandbox().path("origin.git");
        let origin = origin.to_str().expect("the path is UTF-8");
        site.git(&["init", "-q", "--bare", origin]);
        site.git(&["remote", "add", "origin", origin]);
        site.push();
        site.git(&["remote", "set-head", "origin", "main"]);
        site.leave(&site.0.linked, "linked");
        site
    }

    fn sandbox(&self) -> &Sandbox {
        &self.0.sandbox
    }

    fn git_at(&self, directory: &Path, arguments: &[&str]) {
        git_in(self.sandbox(), &system_git(), directory, arguments);
    }

    fn git(&self, arguments: &[&str]) {
        self.git_at(&self.0.main, arguments);
    }

    fn push(&self) {
        self.git(&["push", "-q", "origin", "HEAD:refs/heads/main"]);
    }

    fn commit(&self, directory: &Path, file: &str, subject: &str) {
        fs::write(directory.join(file), "text\n").expect("the file can be written");
        self.git_at(directory, &["add", file]);
        self.git_at(directory, &["commit", "-qm", subject]);
    }

    /// A worktree where agents put them, with a branch of the same name.
    fn add(&self, name: &str) -> PathBuf {
        let path = format!(".worktrees/{name}");
        self.git(&["worktree", "add", "-q", "-b", name, &path]);
        self.0.main.join(path)
    }

    /// Git did nothing in the worktree for four days. What others do there does not count.
    fn leave(&self, path: &Path, name: &str) {
        let then = SystemTime::now() - Duration::from_hours(4 * 24);
        let own = self.0.main.join(".git/worktrees").join(name);
        let log = fs::read_to_string(own.join("logs/HEAD")).expect("git has made this");
        let seconds = then.duration_since(SystemTime::UNIX_EPOCH);
        let seconds = seconds.expect("it is after 1970").as_secs();
        let old = log.lines().map(|line| {
            let (who_and_when, what) = line.split_once('\t').unwrap_or((line, ""));
            let who = who_and_when.rsplitn(3, ' ').last().unwrap_or_default();
            format!("{who} {seconds} +0000\t{what}\n")
        });
        let old: String = old.collect();
        fs::write(own.join("logs/HEAD"), old).expect("the log can be written");
        for trace in ["HEAD", "index"] {
            let file = File::open(own.join(trace)).expect("git has made this");
            file.set_modified(then).expect("its time can be set");
        }
        fs::create_dir_all(path.join(".agents")).expect("the directory can be made");
    }

    fn ork(&self, arguments: &[&str]) -> Run {
        let run = self.sandbox().prepare(arguments).in_dir(&self.0.main).run();
        assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""));
        run
    }

    /// The state of each worktree by the name of its directory.
    fn states(&self) -> Vec<(String, String)> {
        let text = self.ork(&["worktree", "--json"]).stdout;
        let report: Value = serde_json::from_str(&text).expect("the report is JSON");
        let list = report.pointer("/repositories/0/worktrees");
        let list = list.and_then(Value::as_array).expect("there is a list");
        let text = |it: &Value, field: &str| {
            let text = it.get(field).and_then(Value::as_str);
            text.expect("the field is a text").to_owned()
        };
        let state = |it: &Value| {
            let path = PathBuf::from(text(it, "path"));
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            (name.into_owned(), text(it, "state"))
        };
        let mut states: Vec<_> = list.iter().map(state).collect();
        states.sort();
        states
    }
}

#[test]
fn only_what_nobody_needs_any_more_is_removed() {
    let site = Site::new();
    let main = &site.0.main;
    let at = |name: &str| main.join(".worktrees").join(name);
    fs::write(main.join(".env"), "A=1\n").unwrap();
    let names = [
        "busy", "changed", "done", "env", "locked", "open", "recent", "same-env", "stripped",
        "unpushed",
    ];
    for name in names {
        site.add(name);
    }
    fs::write(at("changed").join("new.txt"), "text\n").unwrap();
    fs::write(at("env").join(".env"), "A=2\n").unwrap();
    fs::write(at("same-env").join(".env"), "A=1\n").unwrap();
    fs::remove_file(at("stripped").join(".git")).unwrap();
    site.git(&["worktree", "lock", ".worktrees/locked"]);
    site.commit(&at("unpushed"), "a.txt", "feat: a");
    let start = json!({ "source": "startup", "cwd": at("open") });
    let start = event("SessionStart", ID, start);
    send(site.sandbox(), "claude-code", &start);
    for name in names.into_iter().filter(|name| *name != "recent") {
        site.leave(&at(name), name);
    }
    let program = site.sandbox().program("/bin/sleep", &["60"]);
    let _program = program.in_dir(&at("busy")).start();

    site.ork(&["worktree", "--tidy"]);
    assert!(!at("done").exists() && !at("same-env").exists() && at("stripped").exists());
    let expected = [
        ("busy", "in-use"),
        ("changed", "changed"),
        ("env", "own-files"),
        ("linked", "finished"),
        ("locked", "locked"),
        ("open", "in-use"),
        ("recent", "finished"),
        ("stripped", "gone"),
        ("unpushed", "unpushed"),
    ];
    let expected = expected.map(|(name, state)| (name.to_owned(), state.to_owned()));
    assert_eq!(site.states(), expected);

    let text = site.ork(&["worktree"]).stdout;
    for (name, reason) in [
        ("env", "its .env files are not those of the main worktree"),
        ("recent", "finished, and goes when idle for 3d"),
        ("unpushed", "1 commit on no remote"),
    ] {
        let start = format!(".worktrees/{name} ");
        let line = text.lines().find(|line| line.starts_with(&start));
        let line = line.expect("the worktree is listed");
        assert!(line.ends_with(reason), "{line}");
    }
    assert!(text.contains("so it is yours to remove"), "{text}");
    assert!(
        text.ends_with(
            "removed just now: .worktrees/done (done)\n\
             removed just now: .worktrees/same-env (same-env)\n"
        ),
        "{text}"
    );
    // The branch is still there.
    site.git(&["rev-parse", "--verify", "-q", "refs/heads/done"]);
}

#[test]
fn a_squash_merged_worktree_goes_and_its_branch_stays() {
    let site = Site::new();
    let main = &site.0.main;
    let at = |name: &str| main.join(".worktrees").join(name);
    let names = ["detached", "env", "merged", "more", "partly"];
    for name in names {
        site.add(name);
        site.commit(&at(name), "a.txt", "feat: a");
        site.commit(&at(name), "b.txt", "feat: b");
    }
    site.git_at(&at("detached"), &["checkout", "-q", "--detach"]);
    fs::write(at("env").join(".env"), "A=1\n").unwrap();
    site.commit(&at("more"), "c.txt", "feat: c");
    fs::write(at("partly").join("b.txt"), "better text\n").unwrap();
    site.git_at(&at("partly"), &["commit", "-qam", "fix: b"]);
    // One commit for both, and the default branch has gone on since.
    fs::write(main.join("a.txt"), "text\n").unwrap();
    site.git(&["add", "a.txt"]);
    site.commit(main, "b.txt", "feat: a and b (#1)");
    fs::write(main.join("b.txt"), "other text\n").unwrap();
    site.git(&["commit", "-qam", "fix: b"]);
    for name in names {
        site.leave(&at(name), name);
    }
    // Not before it is on the remote.
    let unpushed = |name: &str| (name.to_owned(), "unpushed".to_owned());
    assert!(site.states().contains(&unpushed("merged")));
    site.push();

    let branch = fs::read_to_string(main.join(".git/refs/heads/merged")).unwrap();
    site.ork(&["worktree", "--tidy"]);
    assert!(!at("merged").exists());
    let expected = [
        unpushed("detached"),
        ("env".to_owned(), "own-files".to_owned()),
        ("linked".to_owned(), "finished".to_owned()),
        unpushed("more"),
        unpushed("partly"),
    ];
    assert_eq!(site.states(), expected);
    let kept = fs::read_to_string(main.join(".git/refs/heads/merged")).unwrap();
    assert_eq!(kept, branch);
    site.git(&["worktree", "add", "-q", ".worktrees/merged", "merged"]);
    assert!(at("merged").join("b.txt").exists());
}

#[test]
fn a_repository_is_tidied_up_once_a_day() {
    let site = Site::new();
    site.ork(&["worktree", "--tidy"]);
    let late = site.add("late");
    site.leave(&late, "late");
    site.ork(&["worktree", "--tidy"]);
    assert!(late.exists());
    let all = site.sandbox().ork(&["worktree", "--all"]).stdout;
    let title = format!("{}\n", site.0.main.display());
    assert!(all.starts_with(&title), "{all}");
    assert!(
        all.contains("finished, and goes with the next clean-up"),
        "{all}"
    );
}

#[test]
fn what_git_does_not_show_keeps_a_worktree_as_well() {
    let site = Site::new();
    let main = &site.0.main;
    let at = |name: &str| main.join(".worktrees").join(name);
    site.commit(main, "a.txt", "feat: a");
    fs::write(main.join(".gitignore"), ".env*\n.worktrees/\nlib/\n").unwrap();
    site.git(&["add", "."]);
    site.git(&["commit", "-qm", "chore: ignore"]);
    site.push();
    let names = [
        "bare", "halfway", "linked-env", "outer", "overlooked", "skipped", "sparse", "tried",
        "vendored",
    ];
    for name in names {
        site.add(name);
    }
    // What a rebase has put aside is only known here.
    fs::create_dir(main.join(".git/worktrees/halfway/rebase-merge")).unwrap();
    // The only copy of a file that the main worktree links to.
    fs::write(at("linked-env").join(".env"), "A=1\n").unwrap();
    symlink(at("linked-env").join(".env"), main.join(".env")).unwrap();
    let inner = ["worktree", "add", "-q", "-b", "inner", ".worktrees/inner"];
    site.git_at(&at("outer"), &inner);
    let inner = at("outer").join(".worktrees/inner");
    fs::write(inner.join("new.txt"), "text\n").unwrap();
    for (name, option) in [
        ("overlooked", "--assume-unchanged"),
        ("skipped", "--skip-worktree"),
        ("sparse", "--skip-worktree"),
    ] {
        site.git_at(&at(name), &["update-index", option, "a.txt"]);
        fs::write(at(name).join("a.txt"), "changed\n").unwrap();
    }
    fs::remove_file(at("sparse").join("a.txt")).unwrap();
    fs::create_dir_all(at("vendored").join("lib/site/.git")).unwrap();
    site.git_at(&at("bare"), &["init", "-q", "--bare", "lib/archive"]);
    // Only the log of this one still knows the commit.
    site.git_at(&at("tried"), &["checkout", "-q", "--detach"]);
    site.commit(&at("tried"), "b.txt", "feat: try");
    site.git_at(&at("tried"), &["checkout", "-q", "--detach", "origin/main"]);
    for name in names {
        site.leave(&at(name), name);
    }

    site.ork(&["worktree", "--tidy"]);
    assert!(!at("sparse").exists() && inner.join("new.txt").exists());
    let expected = [
        ("bare", "around"),
        ("halfway", "halfway"),
        ("inner", "changed"),
        ("linked", "finished"),
        ("linked-env", "own-files"),
        ("outer", "around"),
        ("overlooked", "overlooked"),
        ("skipped", "overlooked"),
        ("tried", "unpushed"),
        ("vendored", "around"),
    ];
    let expected = expected.map(|(name, state)| (name.to_owned(), state.to_owned()));
    assert_eq!(site.states(), expected);
    let text = site.ork(&["worktree"]).stdout;
    assert!(
        text.contains("another repository may be in it, at lib/site"),
        "{text}"
    );
}

#[test]
fn the_commit_of_a_worktree_without_a_branch_is_kept() {
    let site = Site::new();
    let path = site.add("topic");
    site.commit(&path, "a.txt", "feat: a");
    site.git(&["push", "-q", "origin", "topic"]);
    site.git_at(&path, &["checkout", "-q", "--detach"]);
    let other = [
        "worktree", "add", "-q", "--detach", ".worktrees/other", "topic",
    ];
    site.git(&other);
    site.git(&["branch", "-qD", "topic"]);
    site.leave(&path, "topic");
    site.leave(&site.0.main.join(".worktrees/other"), "other");
    site.ork(&["worktree", "--tidy"]);
    assert!(!path.exists());
    // Someone else deletes the branch on the remote.
    site.git(&["update-ref", "-d", "refs/remotes/origin/topic"]);
    let removed: Value = serde_json::from_str(&site.ork(&["worktree", "--json"]).stdout).unwrap();
    let removed = &removed["repositories"][0]["removed"][0];
    let head = removed["head"].as_str().unwrap();
    let reference = format!("refs/ork/removed/{head}");
    site.git(&["rev-parse", "--verify", "-q", &reference]);

    // After a month, nobody needs it any more.
    let records = fs::read_dir(site.sandbox().ork_home().join("worktrees")).unwrap();
    let mut records = records.map(|it| it.unwrap().path());
    let record = records.find(|it| it.extension().is_some_and(|it| it == "json"));
    let record = record.unwrap();
    let kept = site.0.main.join(".git/refs/ork/removed").join(head);
    for (left, is_kept) in [(1, true), (0, false)] {
        let text = fs::read_to_string(&record).unwrap();
        let mut old: Value = serde_json::from_str(&text).unwrap();
        old["tidied"] = json!(0);
        old["removed"][0]["at"] = json!(0);
        fs::write(&record, old.to_string()).unwrap();
        site.ork(&["worktree", "--tidy"]);
        let list = site.ork(&["worktree"]).stdout;
        assert_eq!(list.matches("removed").count(), left, "{list}");
        assert_eq!(kept.exists(), is_kept);
    }
}

#[test]
fn nothing_is_removed_if_nobody_can_tell_where_programs_work() {
    // On Linux, /proc tells it without another program.
    if cfg!(target_os = "linux") {
        return;
    }
    let site = Site::new();
    let done = site.add("done");
    site.leave(&done, "done");
    let lsof = site.sandbox().path("bin/lsof");
    fs::remove_file(&lsof).unwrap();
    site.ork(&["worktree", "--tidy"]);
    assert!(done.exists());
    // That does not count as the time for today.
    symlink("/usr/sbin/lsof", lsof).unwrap();
    site.ork(&["worktree", "--tidy"]);
    assert!(!done.exists());
}

#[test]
fn the_first_prompt_of_a_session_starts_to_tidy_up() {
    for (harness, _) in HARNESSES {
        let site = Site::new();
        let done = site.add("done");
        site.leave(&done, "done");
        let prompt = prompt(harness, ID, site.0.main.to_str().unwrap());
        send(site.sandbox(), harness, &prompt);
        // Looking with ork would start Git there, and then the worktree is in use.
        wait_until("the worktree to go", || !done.exists());
        wait_until("the note about it", || {
            site.ork(&["worktree"]).stdout.contains("removed just now")
        });
    }
}

#[test]
fn a_worktree_may_only_be_added_in_the_folder_for_them() {
    let site = Site::new();
    let (main, linked) = (&site.0.main, &site.0.linked);
    let right = main.join(".worktrees/fix");
    let right = right.to_str().unwrap();
    let back = format!("cd {} && git worktree add ../fix", main.display());
    let elsewhere = format!("git -C {} worktree add -b fix ../fix", main.display());
    let run = |harness: &str, directory: &Path, line: &str| {
        let mut event = command(harness, ID, line);
        event["cwd"] = json!(directory);
        let hook = site.sandbox().prepare(&["hook", harness]);
        hook.input(&event.to_string()).run().stdout
    };
    for (harness, _) in HARNESSES {
        for (directory, line) in [
            (main.as_path(), "git worktree add ../fix origin/main"),
            (main, "git fetch && git worktree add -b fix /tmp/fix"),
            (main, "git worktree add .claude/worktrees/fix"),
            (linked, "git worktree add .worktrees/fix"),
            (Path::new("/"), elsewhere.as_str()),
            (main, "(cd sub); git worktree add sub/fix"),
            (linked, back.as_str()),
        ] {
            let answer = run(harness, directory, line);
            assert!(
                answer.contains("deny") && answer.contains(right),
                "{line}: {answer}"
            );
        }
        let absolute = format!("cd / && git -C {} worktree add {right}", main.display());
        for (directory, line) in [
            (main.as_path(), "git worktree add -b fix .worktrees/fix"),
            (main, absolute.as_str()),
            (main, "git worktree add \"$WT\""),
            (main, "(cd sub && ls) && git worktree add .worktrees/fix"),
            (main, "sh -c 'cd sub' && git worktree add .worktrees/fix"),
            (main, "git worktree add --lock --reas why .worktrees/fix"),
            (main, "git worktree list"),
            (main, "echo git worktree add ../fix"),
            (Path::new("/"), "git worktree add ../fix"),
        ] {
            assert_eq!(run(harness, directory, line), "", "{line}");
        }
    }
    // Nobody had told Git to ignore the folder.
    let rules = fs::read_to_string(main.join(".git/info/exclude")).unwrap();
    assert_eq!(rules.matches("/.worktrees/").count(), 1, "{rules}");
}

#[test]
fn outside_of_a_repository_there_is_nothing_to_list() {
    let run = Sandbox::new().ork(&["worktree"]);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.contains("not in a Git repository"),
        "{}",
        run.stderr
    );
}

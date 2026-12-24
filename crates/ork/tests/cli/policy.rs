//! The file in which the user says what may be used where.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::support::{Run, Sandbox};
use crate::worker::answering;

/// Lets the user write down what they allow.
fn allow(sandbox: &Sandbox, policy: &str) -> PathBuf {
    let file = sandbox.user_home().join(".config/ork/policy.json");
    fs::create_dir_all(file.parent().expect("it is in a directory")).expect("that can be created");
    fs::write(&file, policy).expect("the file can be written");
    file
}

/// Hands out a task in a directory.
fn hand(sandbox: &Sandbox, directory: &Path) -> Run {
    let task = [
        "run", "--harness", "codex", "--model", "gpt-6-luna", "Go.", "--in",
    ];
    sandbox.ork(&[&task[..], &[&directory.display().to_string()]].concat())
}

#[test]
fn without_a_home_nothing_says_what_is_allowed() {
    let task = ["run", "--harness", "codex", "--model", "m-1", "Go."];
    for home in ["", "home"] {
        let sandbox = answering();
        let ork_home = sandbox.ork_home();
        let homes = [
            ("HOME", OsStr::new(home)),
            ("ORK_HOME", ork_home.as_os_str()),
        ];
        let run = sandbox.ork_with(&task, &homes);
        let reason = "could not read what the user allows: HOME is not an absolute path";
        let error = format!("error: {reason}\n");
        assert_eq!((run.code, run.stderr), (Some(1), error));
    }
}

#[test]
fn a_directory_allows_only_what_is_listed_for_it() {
    let sandbox = answering();
    let [work, site, source, other] = ["work", "work/site", "work/site/src", "other"].map(|name| {
        let directory = sandbox.user_home().join(name);
        fs::create_dir_all(&directory).unwrap();
        fs::canonicalize(directory).unwrap()
    });
    let policy = json!({
        "~/work": [
            { "harness": "claude-code", "account": "~/.claude-second" },
            { "harness": "codex", "model": "gpt-5*" },
        ],
        site.to_str().unwrap(): [{ "harness": "codex", "model": "gpt-6-*" }],
    });
    let file = allow(&sandbox, &policy.to_string());
    for directory in [&other, &site, &source] {
        assert_eq!(hand(&sandbox, directory).code, Some(0), "{directory:?}");
    }
    let run = hand(&sandbox, &work);
    let home = sandbox.user_home().display().to_string();
    let refusal = format!(
        "error: the user does not allow codex gpt-6-luna on the account of {home}/.codex in {}\n\
         allowed there: claude-code on the account of {home}/.claude-second, codex gpt-5*\n\
         only the user changes that, in {}\n",
        work.display(),
        file.display()
    );
    assert_eq!((run.code, run.stderr), (Some(1), refusal));
    assert!(!sandbox.ork_home().join("runs/4").exists());
}

#[test]
fn a_worktree_allows_no_more_than_its_repository() {
    let sandbox = answering();
    let (main, second) = sandbox.repository();
    let [all, open, secret] = ["", "open", "secret"].map(|name| {
        for worktree in [&main, &second] {
            fs::create_dir_all(worktree.join(name)).unwrap();
        }
        main.join(name).display().to_string()
    });
    let codex = json!([{ "harness": "codex" }]);
    for (policy, name, is_allowed) in [
        (json!({ &all: [] }), "", false),
        (json!({ &all: [] }), "open", false),
        (json!({ &secret: [] }), "secret", false),
        (json!({ &secret: [] }), "open", true),
        // Here as well, the closest directory counts.
        (json!({ &all: [], &open: codex }), "open", true),
        (json!({ &all: [], &open: codex }), "secret", false),
    ] {
        allow(&sandbox, &policy.to_string());
        for worktree in [&main, &second] {
            let run = hand(&sandbox, &worktree.join(name));
            assert_eq!(run.code == Some(0), is_allowed, "{policy} {name}");
            let is_refused = run.stderr.contains("\nallowed there: nothing\n");
            assert_eq!(is_refused, !is_allowed, "{}", run.stderr);
        }
    }
}

#[test]
fn a_repository_can_do_without_a_main_worktree() {
    let sandbox = answering();
    let (main, second) = sandbox.repository();
    let config = main.join(".git/config");
    fs::write(config, "[core]\n\tbare = true\n").unwrap();
    // Nothing is checked out beside a bare repository, so this directory is no part of it.
    let secret = main.join("secret");
    fs::create_dir(&secret).unwrap();
    fs::create_dir(second.join("secret")).unwrap();
    for (listed, code) in [(secret, 0), (main, 1)] {
        let policy = json!({ listed.to_str().unwrap(): [] });
        allow(&sandbox, &policy.to_string());
        let run = hand(&sandbox, &second.join("secret"));
        assert_eq!(run.code, Some(code), "{}", run.stderr);
    }
}

#[test]
fn outside_of_a_repository_no_file_called_config_is_read() {
    let sandbox = answering();
    // Whoever reads a pipe waits until somebody writes into it.
    let pipe = sandbox.path("config").display().to_string();
    let made = sandbox.program("/usr/bin/mkfifo", &[&pipe]).run();
    assert_eq!(made.code, Some(0), "{}", made.stderr);
    assert_eq!(hand(&sandbox, &sandbox.path("")).code, Some(0));
}

#[test]
fn an_account_is_a_home_or_the_variable_with_a_key() {
    let sandbox = answering();
    let consult = ["consult", "--harness", "codex", "--model", "m-1", "Why?"];
    let ask = |policy: &Value, variables: &[(&str, &OsStr)]| {
        let listed = json!({ sandbox.user_home().parent().unwrap().to_str().unwrap(): [policy] });
        allow(&sandbox, &listed.to_string());
        sandbox.ork_with(&consult, variables).code
    };
    let home = json!({ "harness": "codex", "account": "~/.codex" });
    let key = json!({ "harness": "codex", "account": "CODEX_API_KEY" });
    let with_key = [("CODEX_API_KEY", OsStr::new("k"))];
    let elsewhere = [("CODEX_HOME", OsStr::new("/second"))];
    assert_eq!(ask(&home, &[]), Some(0));
    assert_eq!(ask(&home, &with_key), Some(1));
    assert_eq!(ask(&home, &elsewhere), Some(1));
    assert_eq!(ask(&key, &with_key), Some(0));
}

#[test]
fn whoever_goes_on_with_a_run_needs_the_permission_too() {
    let sandbox = answering();
    let (main, _) = sandbox.repository();
    assert_eq!(hand(&sandbox, &main).code, Some(0));
    allow(&sandbox, &json!({ main.to_str().unwrap(): [] }).to_string());
    let run = sandbox.ork(&["consult", "--after", "1", "Why?"]);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.contains("allowed there: nothing"),
        "{}",
        run.stderr
    );
}

#[test]
fn a_file_behind_a_link_that_leads_nowhere_is_a_mistake() {
    let sandbox = answering();
    let file = allow(&sandbox, "{}");
    let directory = file.parent().unwrap();
    // This link leads to a directory without the file, so there are no limits.
    fs::remove_file(&file).unwrap();
    fs::remove_dir(directory).unwrap();
    symlink(sandbox.path("bin"), directory).unwrap();
    assert_eq!(hand(&sandbox, &sandbox.path("")).code, Some(0));

    let refuses = |link: &Path| {
        let run = hand(&sandbox, &sandbox.path(""));
        let reason = format!(
            "error: could not read what the user allows: {}: {}: this link leads nowhere\n",
            file.display(),
            link.display()
        );
        assert_eq!((run.code, run.stderr), (Some(1), reason));
    };
    fs::remove_file(directory).unwrap();
    symlink(sandbox.path("gone"), directory).unwrap();
    refuses(directory);
    fs::remove_file(directory).unwrap();
    fs::create_dir(directory).unwrap();
    symlink(sandbox.path("gone"), &file).unwrap();
    refuses(&file);
}

#[test]
fn with_a_mistake_in_the_file_nothing_is_allowed() {
    let sandbox = answering();
    for (policy, reason) in [
        ("{", "EOF while parsing"),
        ("{} {}", "trailing characters"),
        (
            r#"{ "~": [{ "harness": "codex", "modell": "m" }] }"#,
            "unknown field `modell`",
        ),
        (
            r#"{ "user": [{ "harness": "codex" }] }"#,
            "user: neither from / nor from ~",
        ),
        (
            r#"{ "~/nowhere": [{ "harness": "codex" }] }"#,
            "/user/nowhere: No such file",
        ),
        (
            r#"{ "~/.config/ork/policy.json": [] }"#,
            "/user/.config/ork/policy.json: not a directory",
        ),
        (
            r#"{ "~": [{ "harness": "claude" }] }"#,
            "claude: the harnesses are claude-code, codex, antigravity, opencode, kiro",
        ),
        (
            r#"{ "~": [], "~": [{ "harness": "codex" }] }"#,
            "~: another entry is about the same directory",
        ),
        (
            r#"{ "~": [], "~/../user": [{ "harness": "codex" }] }"#,
            "~/../user: another entry is about the same directory",
        ),
        (
            r#"{ "~": [{ "harness": "codex", "credits": "yes" }] }"#,
            "invalid type: string \"yes\", expected a boolean",
        ),
    ] {
        let file = allow(&sandbox, policy);
        let run = hand(&sandbox, &sandbox.path(""));
        let start = format!(
            "error: could not read what the user allows: {}: ",
            file.display()
        );
        assert_eq!(run.code, Some(1), "{policy}");
        assert!(run.stderr.starts_with(&start), "{}", run.stderr);
        assert!(run.stderr.contains(reason), "{}", run.stderr);
    }
}

#[test]
fn a_linked_worktree_cannot_spend_credits_that_its_repository_forbids() {
    let sandbox = Sandbox::new();
    let (main, second) = sandbox.repository();
    let limits = json!({"id":2,"result":{"rateLimits":{
        "limitId":"codex",
        "primary":{"usedPercent":100,"windowDurationMins":10080,"resetsAt":2_000_000_000u64},
        "credits":{"hasCredits":true,"unlimited":false,"balance":"10.00"}
    }}});
    sandbox.script(
        "bin/codex",
        &format!(
            "if [ \"$ORK_RUN\" = quota ]; then\n\
             while read -r line; do case \"$line\" in \
             *'\"initialize\"'*) echo '{{\"id\":1,\"result\":{{}}}}' ;; \
             *'\"account/rateLimits/read\"'*) printf '%s\\n' '{limits}' ;; esac; done; exit 0\n\
             fi\n/bin/cat > /dev/null\n{}",
            crate::worker::print(crate::worker::WORKERS[1].2)
        ),
    );

    // The linked worktree permits credits, but the main repository permits codex without credits.
    let policy = json!({
        main.to_str().unwrap(): [{ "harness": "codex" }],
        second.to_str().unwrap(): [{ "harness": "codex", "credits": true }],
    });
    allow(&sandbox, &policy.to_string());
    let refused = hand(&sandbox, &second);
    assert_eq!(refused.code, Some(1));
    assert!(
        refused.stderr.contains("spend its bought credits"),
        "{}",
        refused.stderr
    );

    // Once the repository allows credits too, the linked worktree may spend them.
    let policy = json!({
        main.to_str().unwrap(): [{ "harness": "codex", "credits": true }],
        second.to_str().unwrap(): [{ "harness": "codex", "credits": true }],
    });
    allow(&sandbox, &policy.to_string());
    assert_eq!(hand(&sandbox, &second).code, Some(0));
}

#[test]
fn broken_or_dangling_worktree_registration_refuses_delegation_under_policy() {
    let sandbox = answering();
    let (main, second) = sandbox.repository();
    let moved = sandbox.path("moved-worktree");
    fs::rename(&second, &moved).unwrap();
    let dangling = sandbox.path("dangling-worktree");
    fs::create_dir_all(&dangling).unwrap();
    fs::write(dangling.join(".git"), "gitdir: /nowhere/at/all\n").unwrap();

    // Without a policy file, neither `ork run` nor `ork consult` is blocked.
    for dir in [&moved, &dangling] {
        assert_eq!(hand(&sandbox, dir).code, Some(0), "{dir:?}");
    }

    // With a policy file present, both `ork run` and `ork consult` refuse and mention repair.
    let file = allow(&sandbox, &json!({ main.to_str().unwrap(): [] }).to_string());
    for dir in [&moved, &dangling] {
        let run = hand(&sandbox, dir);
        let consult = sandbox.ork(&[
            "consult",
            "--harness",
            "codex",
            "--model",
            "gpt-6-luna",
            "--in",
            &dir.display().to_string(),
            "Check.",
        ]);
        for res in [run, consult] {
            assert_eq!(res.code, Some(1), "{dir:?}: {}", res.stdout);
            assert!(
                res.stderr.contains("git worktree repair")
                    && res.stderr.contains(&file.display().to_string()),
                "{dir:?}: {}",
                res.stderr
            );
        }
    }

    // Repairing the worktree registration brings the main repository's policy rule back into force.
    let real_moved = fs::canonicalize(&moved).unwrap();
    fs::write(
        main.join(".git/worktrees/fix/gitdir"),
        format!("{}\n", real_moved.join(".git").display()),
    )
    .unwrap();
    let repaired = hand(&sandbox, &moved);
    assert_eq!(repaired.code, Some(1));
    assert!(
        repaired.stderr.contains("allowed there: nothing"),
        "{}",
        repaired.stderr
    );
}

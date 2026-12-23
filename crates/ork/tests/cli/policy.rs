//! The file in which the user says what may be used where.

use std::ffi::OsStr;
use std::fs;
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
    allow(&sandbox, &json!({ main.to_str().unwrap(): [] }).to_string());
    for directory in [&main, &second] {
        let run = hand(&sandbox, directory);
        let refusal = "\nallowed there: nothing\n";
        assert!(run.stderr.contains(refusal), "{}", run.stderr);
    }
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
fn with_a_mistake_in_the_file_nothing_is_allowed() {
    let sandbox = answering();
    for (policy, reason) in [
        ("{", "EOF while parsing"),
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

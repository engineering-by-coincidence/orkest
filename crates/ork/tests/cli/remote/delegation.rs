//! `ork run` and `ork consult` on another machine over SSH.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use serde_json::{Value, json};

use super::{HOST, Pair, this_machine};
use crate::harness::{agent, name, prompt, send};
use crate::support::wait_until;
use crate::worker::{WORKERS, print};

fn install_remote_codex(pair: &Pair, extra: &str) {
    let dir_log = pair.remote_home.join("worker-pwd");
    let args_log = pair.remote_home.join("worker-args");
    let input_log = pair.remote_home.join("worker-input");
    let script = format!(
        "[ \"$ORK_RUN\" = quota ] && exit 1\n\
         /bin/pwd -P >> '{}'\n\
         echo \"$*\" > '{}'\n\
         /bin/cat > '{}'\n\
         {extra}",
        dir_log.display(),
        args_log.display(),
        input_log.display(),
    );
    pair.remote_script("codex", &script);
}

fn remote_worker_input(pair: &Pair) -> String {
    fs::read_to_string(pair.remote_home.join("worker-input")).expect("worker input logged")
}

fn remote_worker_pds(pair: &Pair) -> Vec<String> {
    fs::read_to_string(pair.remote_home.join("worker-pwd"))
        .expect("worker pwd logged")
        .lines()
        .map(str::to_owned)
        .collect()
}

fn busy_remote_pair() -> (Pair, std::path::PathBuf) {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);
    let answer = WORKERS.get(1).expect("codex entry").2;
    let start = answer
        .replace("ANSWER", "Working there.")
        .trim_end_matches(r#"{"type":"turn.completed"}"#)
        .to_owned();
    let stopped = pair.remote_home.join("stopped");
    let busy_script = format!(
        "case \"$*\" in *resume*)\n{}\nexit;; esac\n\
         trap 'echo > \"{}\"; exit 1' INT\n\
         {}\n\
         while :; do /bin/sleep 0.05; done",
        print(answer),
        stopped.display(),
        print(&start)
    );
    install_remote_codex(&pair, &busy_script);
    (pair, stopped)
}

#[test]
fn quotes_substitutions_newlines_and_300kb_texts_arrive_unchanged() {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);
    install_remote_codex(&pair, &print(WORKERS[1].2));

    let local_dir = pair.sandbox.user_home().join("proj");
    let remote_dir = pair.remote_home.join("proj");
    fs::create_dir_all(&local_dir).unwrap();
    fs::create_dir_all(&remote_dir).unwrap();

    let tricky_head = "Keep 'single' and \"double\" quotes,\n\
                       $(echo MUST_NOT_EXPAND) `echo NO_BACKTICK` $HOME $PATH\n\
                       line three.";
    let big_tail = "abcde12345\n".repeat(28_000);
    let expected_body = format!("{tricky_head}\n\n{big_tail}");
    let expected_body = expected_body.trim();

    let run = pair
        .sandbox
        .prepare(&[
            "--on", HOST, "consult", "--web", "--harness", "codex", "--model", "m-1", "--effort",
            "high", "--limit", "2m", tricky_head, "-",
        ])
        .in_dir(&local_dir)
        .input(&big_tail)
        .run();
    assert_eq!(
        (run.code, run.stdout.as_str()),
        (Some(0), "ANSWER\n"),
        "{}",
        run.stderr
    );

    let last_ssh_arg = pair.ssh_args().pop().unwrap();
    assert!(last_ssh_arg.contains(r"'\''--web'\''"), "{last_ssh_arg}");
    assert!(
        last_ssh_arg.ends_with(r"'\''--limit=120s'\'' '\''--web'\'' '\''-'\'''"),
        "{last_ssh_arg}"
    );
    assert!(!last_ssh_arg.contains("MUST_NOT_EXPAND"), "{last_ssh_arg}");
    assert!(remote_worker_input(&pair).ends_with(expected_body));
}

#[test]
fn directories_below_home_outside_home_missing_there_hints_and_after_work() {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);
    install_remote_codex(&pair, &print(WORKERS[1].2));

    let local_sub = pair.sandbox.user_home().join("work/site");
    let remote_sub = pair.remote_home.join("work/site");
    fs::create_dir_all(&local_sub).unwrap();
    fs::create_dir_all(&remote_sub).unwrap();

    let first = pair
        .sandbox
        .prepare(&[
            "--on", HOST, "run", "--harness", "codex", "--model", "m-1", "First.",
        ])
        .in_dir(&local_sub)
        .run();
    assert_eq!(
        (first.code, first.stdout.as_str()),
        (Some(0), "ANSWER\n"),
        "{}",
        first.stderr
    );
    assert!(pair.ssh_args().pop().unwrap().contains("--in=work/site'"));

    for hint in [
        "to watch it: ork --on builder run follow 1",
        "to tell it something: ork --on builder run steer 1 '...'",
        "to go on with it: ork --on builder run --after 1 '...'",
    ] {
        assert!(first.stderr.contains(hint), "{}", first.stderr);
    }
    let worker_prompt = remote_worker_input(&pair);
    assert!(worker_prompt.contains("`ork gate --`") && !worker_prompt.contains("--on builder"));

    let second = pair
        .sandbox
        .ork(&["run", "--on", HOST, "--after", "1", "Second."]);
    assert_eq!((second.code, second.stdout.as_str()), (Some(0), "ANSWER\n"));
    let after_arg = pair.ssh_args().pop().unwrap();
    assert!(after_arg.contains("--after=1'") && !after_arg.contains("--in="));
    let real_remote_sub = fs::canonicalize(&remote_sub).unwrap().display().to_string();
    assert_eq!(
        remote_worker_pds(&pair),
        [real_remote_sub.clone(), real_remote_sub]
    );
}

#[test]
fn outside_home_and_missing_remote_directories_are_handled() {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);
    install_remote_codex(&pair, &print(WORKERS[1].2));

    let outside = pair.sandbox.path("shared-outside");
    fs::create_dir_all(&outside).unwrap();
    let real_outside = fs::canonicalize(&outside).unwrap();
    let third = pair.sandbox.ork(&[
        "--on",
        HOST,
        "run",
        "--harness",
        "codex",
        "--model",
        "m-1",
        "--in",
        outside.to_str().unwrap(),
        "Third.",
    ]);
    assert_eq!(third.code, Some(0), "{}", third.stderr);
    assert_eq!(
        remote_worker_pds(&pair),
        [real_outside.display().to_string()]
    );

    // Where a link leads on this machine says nothing about the other one.
    let link = pair.sandbox.path("link");
    symlink(&outside, &link).unwrap();
    let linked = link.join("..").join("link");
    let fourth = [
        "--on", HOST, "run", "--harness", "codex", "--model", "m-1", "Fourth.", "--in",
    ];
    let fourth = pair
        .sandbox
        .ork(&[&fourth[..], &[linked.to_str().unwrap()]].concat());
    assert_eq!(fourth.code, Some(0), "{}", fourth.stderr);
    let asked = pair.ssh_args().pop().unwrap();
    assert!(
        asked.contains(&format!("--in={}'", link.display())),
        "{asked}"
    );

    let only_local = pair.sandbox.user_home().join("missing-there");
    fs::create_dir_all(&only_local).unwrap();
    let missing = pair
        .sandbox
        .prepare(&[
            "--on", HOST, "run", "--harness", "codex", "--model", "m-1", "Fail.",
        ])
        .in_dir(&only_local)
        .run();
    assert_eq!(missing.code, Some(1));
    let expected_remote_path = fs::canonicalize(&pair.remote_home)
        .unwrap()
        .join("missing-there");
    assert!(
        missing.stderr.contains(&format!(
            "error: on {HOST}, cannot work in {}: ",
            expected_remote_path.display()
        )) && missing.stderr.contains("with `--in <directory>`"),
        "{}",
        missing.stderr
    );
}

#[test]
fn a_folder_can_be_somewhere_else_on_the_other_machine() {
    let pair = Pair::new();
    install_remote_codex(&pair, &print(WORKERS[1].2));
    let disk = pair.sandbox.path("disk/code");
    let policy = json!({ "hosts": { HOST: {
        "~/projects": disk,
        "~/projects/tools": "~/bin",
        "~/projects/all": "~",
    } } });
    pair.allow_raw(&policy.to_string());

    let home = pair.sandbox.user_home();
    let there = &pair.remote_home;
    for (here, asked, there) in [
        (
            "projects/site",
            format!("{}/site", disk.display()),
            disk.join("site"),
        ),
        ("projects", disk.display().to_string(), disk.clone()),
        ("projects/tools/a", "bin/a".to_owned(), there.join("bin/a")),
        ("projects/all", ".".to_owned(), there.clone()),
        // Only whole names count.
        (
            "projects-2",
            "projects-2".to_owned(),
            there.join("projects-2"),
        ),
    ] {
        fs::create_dir_all(home.join(here)).unwrap();
        fs::create_dir_all(&there).unwrap();
        let task = [
            "--on", HOST, "run", "--harness", "codex", "--model", "m-1", "Go.",
        ];
        let inside = pair.sandbox.prepare(&task).in_dir(&home.join(here)).run();
        assert_eq!(inside.code, Some(0), "{here}: {}", inside.stderr);
        let named = [&task[..], &["--in", here]].concat();
        let named = pair.sandbox.prepare(&named).in_dir(&home).run();
        assert_eq!(named.code, Some(0), "{here}: {}", named.stderr);
        let sent = pair.ssh_args().pop().unwrap();
        assert!(sent.contains(&format!("--in={asked}'")), "{here}: {sent}");
        let real = fs::canonicalize(&there).unwrap().display().to_string();
        let places = remote_worker_pds(&pair);
        assert!(
            places.ends_with(&[real.clone(), real]),
            "{here}: {places:?}"
        );
    }
}

#[test]
fn follow_steer_and_remote_status_caller_work_across_ssh() {
    let (pair, stopped) = busy_remote_pair();
    send(
        &pair.sandbox,
        "claude-code",
        &prompt("claude-code", "local-s", "/"),
    );
    let expected_caller = format!("{}@{}", name(&pair.sandbox, "local-s"), this_machine());

    let local_work = pair.sandbox.user_home().join("task");
    fs::create_dir_all(&local_work).unwrap();
    fs::create_dir_all(pair.remote_home.join("task")).unwrap();

    let running_task = agent(
        &pair.sandbox,
        "claude-code",
        "local-s",
        &[
            "--on", HOST, "run", "--harness", "codex", "--model", "m-1", "Build it.",
        ],
    )
    .in_dir(&local_work)
    .start();

    let remote_record = pair.remote_home.join(".cache/ork/runs/1/record.json");
    wait_until("remote worker session s-1", || {
        fs::read_to_string(&remote_record).is_ok_and(|text| text.contains("s-1"))
    });

    let status_text = pair.sandbox.ork(&["--on", HOST, "status"]).stdout;
    assert!(status_text.contains(&format!("a task from {expected_caller}")));
    let status_json = pair.sandbox.ork(&["--on", HOST, "status", "--json"]).stdout;
    let parsed: Value = serde_json::from_str(&status_json).unwrap();
    assert_eq!(parsed["runs"][0]["caller"], expected_caller);

    let busy_err = pair
        .sandbox
        .ork(&["--on", HOST, "consult", "--after", "1", "Why?"]);
    assert_eq!(busy_err.code, Some(1));
    assert!(
        busy_err
            .stderr
            .contains("to tell it something: ork --on builder run steer 1 '...'")
    );

    let steer = pair
        .sandbox
        .prepare(&["--on", HOST, "run", "steer", "1", "Use", "-"])
        .input("spaces\n")
        .run();
    assert_eq!(
        (steer.code, steer.stderr.as_str()),
        (Some(0), "run 1 was interrupted, and goes on with that\n")
    );
    assert_eq!(running_task.finish().stdout, "ANSWER\n");
    assert!(Path::new(&stopped).exists());
    assert!(remote_worker_input(&pair).ends_with("Use\n\nspaces"));

    let follow_a = pair.sandbox.ork(&["--on", HOST, "run", "follow", "1"]);
    // The pages are for a run on this machine.
    let follow_b = pair
        .sandbox
        .ork(&["--on", HOST, "run", "follow", "1", "--view"]);
    assert_eq!(
        (&follow_a.stdout, &follow_a.stderr),
        (&follow_b.stdout, &follow_b.stderr)
    );
    assert!(!pair.ssh_args().pop().unwrap().contains("--view"));
    assert!(follow_a.stdout.contains("Working there."));
    assert!(
        follow_a
            .stderr
            .contains("to go on with it: ork --on builder run --after 1 '...'")
    );
    let follow_json = pair
        .sandbox
        .ork(&["run", "follow", "1", "--on", HOST, "--json"]);
    let report: Value = serde_json::from_str(&follow_json.stdout).unwrap();
    assert_eq!(report["answer"], "ANSWER");

    let late = pair
        .sandbox
        .ork(&["--on", HOST, "run", "steer", "1", "Stop."]);
    assert_eq!(
        (late.code, late.stderr.as_str()),
        (
            Some(1),
            "error: run 1 has ended\nto go on with it: ork --on builder run --after 1 '...'\n"
        )
    );
}

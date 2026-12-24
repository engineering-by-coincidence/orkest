//! One task per worktree: exclusive locking, `--after`, concurrent starts, steering and consults.

use std::fs;
use std::os::unix::fs::symlink;

use crate::support::{Running, Sandbox, wait_until};
use crate::worker::{WORKERS, busy, codex, install, print, wait_for_words};

#[test]
fn one_task_runs_in_a_worktree_at_a_time_while_consult_and_other_worktrees_go_on() {
    let sandbox = Sandbox::new();
    let (main, second) = sandbox.repository();
    let link = sandbox.path("via-link");
    symlink(&main, &link).unwrap();
    fs::write(second.join("finish"), "").unwrap();

    let answer = WORKERS[1].2;
    let start = answer
        .replace("ANSWER", "I look.")
        .trim_end_matches(r#"{"type":"turn.completed"}"#)
        .to_owned();
    let script = format!(
        "[ \"$ORK_RUN\" = quota ] && exit 1\n\
         /bin/cat > /dev/null\n\
         if [ -e finish ]; then\n{}\nexit 0\nfi\n\
         case \"$*\" in *resume* | *read-only*)\n{}\nexit 0\n;; esac\n\
         trap 'exit 1' INT\n{}\nwhile :; do /bin/sleep 0.05; done",
        print(answer),
        print(answer),
        print(&start),
    );
    sandbox.script("bin/codex", &script);

    let sub = main.join("src").display().to_string();
    let active = sandbox
        .prepare(&[
            "run", "--harness", "codex", "--model", "m-1", "--in", &sub, "Work.",
        ])
        .start();
    wait_for_words(&sandbox);

    for target in [&main, &link] {
        let place = target.display().to_string();
        let refused = sandbox.ork(&[
            "run", "--harness", "codex", "--model", "m-1", "--in", &place, "Second.",
        ]);
        let expected = format!(
            "error: run 1 works in {} at the moment\n\
             wait for it with ork run follow 1, or use another worktree\n",
            main.display()
        );
        assert_eq!((refused.code, refused.stderr), (Some(1), expected));
    }
    assert!(!sandbox.ork_home().join("runs/2").exists());

    // A consultation only reads, so it neither takes nor respects the worktree lock.
    let main_dir = main.display().to_string();
    let consult = sandbox.ork(&[
        "consult", "--harness", "codex", "--model", "m-1", "--in", &main_dir, "Why?",
    ]);
    assert_eq!(
        (consult.code, consult.stdout.as_str()),
        (Some(0), "ANSWER\n")
    );

    // Another worktree of the same repository runs concurrently.
    let second_dir = second.display().to_string();
    let parallel = sandbox.ork(&[
        "run", "--harness", "codex", "--model", "m-1", "--in", &second_dir, "Elsewhere.",
    ]);
    assert_eq!(
        (parallel.code, parallel.stdout.as_str()),
        (Some(0), "ANSWER\n")
    );

    // Steering goes on with the same run.
    assert_eq!(sandbox.ork(&["run", "steer", "1", "Finish."]).code, Some(0));
    assert_eq!(active.finish().stdout, "ANSWER\n");
}

#[test]
fn after_is_also_refused_while_another_task_works_in_that_worktree() {
    let sandbox = Sandbox::new();
    let (main, _) = sandbox.repository();
    let first_out = WORKERS[1].2;
    let second_start = r#"{"type":"thread.started","thread_id":"s-2"}
{"type":"item.completed","item":{"type":"agent_message","text":"Busy."}}"#;
    let marker = sandbox.path("hold");
    let script = format!(
        "[ \"$ORK_RUN\" = quota ] && exit 1\n/bin/cat > /dev/null\n\
         if [ -e '{}' ]; then\ntrap 'exit 1' INT\n{}\nwhile :; do /bin/sleep 0.05; done\nfi\n{}",
        marker.display(),
        print(second_start),
        print(first_out),
    );
    sandbox.script("bin/codex", &script);

    let main_dir = main.display().to_string();
    let first = sandbox.ork(&[
        "run", "--harness", "codex", "--model", "m-1", "--in", &main_dir, "First.",
    ]);
    assert_eq!(first.code, Some(0));

    fs::write(&marker, "").unwrap();
    let sub = main.join("src").display().to_string();
    let second = sandbox
        .prepare(&[
            "run", "--harness", "codex", "--model", "m-1", "--in", &sub, "Second.",
        ])
        .start();
    let record_two = sandbox.ork_home().join("runs/2/record.json");
    wait_until("run 2 starts", || {
        fs::read_to_string(&record_two).is_ok_and(|it| it.contains("s-2"))
    });

    let resumed = sandbox.ork(&["run", "--after", "1", "Continue first."]);
    let expected = format!(
        "error: run 2 works in {} at the moment\n\
         wait for it with ork run follow 2, or use another worktree\n",
        main.display()
    );
    assert_eq!((resumed.code, resumed.stderr), (Some(1), expected));

    fs::remove_file(&marker).unwrap();
    let consult = sandbox.ork(&["consult", "--after", "1", "Read-only follow-up."]);
    assert_eq!(
        (consult.code, consult.stdout.as_str()),
        (Some(0), "ANSWER\n")
    );
    drop(second);
}

#[test]
fn a_consultation_does_not_block_a_task_and_a_killed_task_releases_its_lock() {
    let sandbox = Sandbox::new();
    let stopped = sandbox.path("stopped");
    let answer = WORKERS[1].2;
    let start = answer
        .replace("ANSWER", "Reading.")
        .trim_end_matches(r#"{"type":"turn.completed"}"#)
        .to_owned();
    let script = format!(
        "[ \"$ORK_RUN\" = quota ] && exit 1\n/bin/cat > /dev/null\n\
         case \"$*\" in *read-only*)\n\
         trap 'echo > \"{}\"; exit 1' INT\n{}\nwhile :; do /bin/sleep 0.05; done;; esac\n{}",
        stopped.display(),
        print(&start),
        print(answer),
    );
    sandbox.script("bin/codex", &script);

    let consult = sandbox
        .prepare(&[
            "consult", "--harness", "codex", "--model", "m-1", "Question?",
        ])
        .start();
    wait_for_words(&sandbox);

    let task = sandbox.ork(&["run", "--harness", "codex", "--model", "m-1", "Task."]);
    assert_eq!((task.code, task.stdout.as_str()), (Some(0), "ANSWER\n"));
    drop(consult);
    wait_until("consult stops", || stopped.exists());

    // Abrupt process termination releases the worktree lock once the worker has stopped.
    let busy_sandbox = busy();
    let hand = ["run", "--harness", "codex", "--model", "m-1", "Fix."];
    let killed = busy_sandbox.prepare(&hand).start();
    wait_for_words(&busy_sandbox);
    drop(killed);
    wait_until("worker stops", || busy_sandbox.path("stopped").exists());
    wait_until("lock released", || {
        !busy_sandbox.ork(&["status"]).stdout.contains("run 1 ")
    });

    install(&busy_sandbox, "codex", &print(WORKERS[1].2));
    let after_kill = busy_sandbox.ork(&hand);
    assert_eq!(
        (after_kill.code, after_kill.stdout.as_str()),
        (Some(0), "ANSWER\n")
    );
}

#[test]
fn a_killed_run_keeps_its_worktree_locked_until_its_worker_finishes_stopping() {
    let sandbox = Sandbox::new();
    let (main, _) = sandbox.repository();
    let (signalled, ended) = (sandbox.path("signalled"), sandbox.path("ended"));
    let answer = WORKERS[1].2;
    let start = answer
        .replace("ANSWER", "I look.")
        .trim_end_matches(r#"{"type":"turn.completed"}"#)
        .to_owned();
    let script = format!(
        "[ \"$ORK_RUN\" = quota ] && exit 1\n\
         /bin/cat > /dev/null\n\
         if [ -e '{}' ]; then\n{}\nexit 0\nfi\n\
         trap 'echo > \"{}\"; /bin/sleep 0.8; echo > \"{}\"; exit 1' INT\n\
         {}\n\
         while :; do /bin/sleep 0.05; done",
        ended.display(),
        print(answer),
        signalled.display(),
        ended.display(),
        print(&start),
    );
    sandbox.script("bin/codex", &script);

    let main_dir = main.display().to_string();
    let hand = [
        "run", "--harness", "codex", "--model", "m-1", "--in", &main_dir, "Work.",
    ];
    let killed = sandbox.prepare(&hand).start();
    wait_for_words(&sandbox);
    drop(killed);
    wait_until("watcher signals worker", || signalled.exists());

    // The supervisor is dead, yet the worker is still finishing; a second task must be refused.
    let too_soon = sandbox.ork(&hand);
    let refusal = format!(
        "error: run 1 works in {} at the moment\n\
         wait for it with ork run follow 1, or use another worktree\n",
        main.display()
    );
    assert_eq!((too_soon.code, too_soon.stderr), (Some(1), refusal));

    wait_until("worker exits", || ended.exists());
    wait_until("watcher releases lock", || {
        sandbox
            .ork(&["status"])
            .stdout
            .lines()
            .all(|line| !line.starts_with("run 1 "))
    });
    let after = sandbox.ork(&hand);
    assert_eq!((after.code, after.stdout.as_str()), (Some(0), "ANSWER\n"));
}

#[test]
fn of_several_tasks_starting_at_the_same_moment_exactly_one_goes_ahead() {
    let slow = format!("/bin/sleep 0.3\n{}", print(WORKERS[1].2));
    let sandbox = codex(&slow);
    let (main, _) = sandbox.repository();
    let root = main.display().to_string();
    let sub = main.join("src").display().to_string();
    let places = [&root, &sub, &root, &sub, &root, &sub];
    let started: Vec<_> = places
        .into_iter()
        .map(|place| {
            sandbox
                .prepare(&[
                    "run", "--harness", "codex", "--model", "m-1", "--in", place, "Go.",
                ])
                .start()
        })
        .collect();
    let outcomes: Vec<_> = started.into_iter().map(Running::finish).collect();
    let winners = outcomes.iter().filter(|run| run.code == Some(0)).count();
    assert_eq!(winners, 1);
    for loser in outcomes.iter().filter(|run| run.code != Some(0)) {
        assert_eq!(loser.code, Some(1));
        assert!(loser.stderr.contains("ork run follow "), "{}", loser.stderr);
        assert!(
            loser.stderr.contains("use another worktree"),
            "{}",
            loser.stderr
        );
    }
}

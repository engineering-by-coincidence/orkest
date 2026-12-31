//! Atomic claiming, handover upon first output, non-renamable directories, and dead supervisors.

use std::fs;
use std::thread::sleep;
use std::time::Duration;

use crate::support::{Sandbox, wait_until};
use crate::worker::{WORKERS, call, install, print, wait_for_words};

const HAND: [&str; 7] = ["run", "--harness", "codex", "--model", "m-1", "Fix", "it."];

fn turn_start(text: &str) -> String {
    WORKERS[1]
        .2
        .replace("ANSWER", text)
        .trim_end_matches(r#"{"type":"turn.completed"}"#)
        .to_owned()
}

#[test]
fn steering_hears_when_the_resumed_cli_cannot_start() {
    let sandbox = Sandbox::new();
    let bin = sandbox.path("bin/codex");
    let script = format!(
        "[ \"$ORK_RUN\" = quota ] && exit 1\n/bin/cat > /dev/null\n\
         trap 'printf \"#!/nowhere\\n\" > \"{}\"; exit 1' INT\n{}\n\
         while :; do /bin/sleep 0.05; done",
        bin.display(),
        print(&turn_start("I look.")),
    );
    sandbox.script("bin/codex", &script);

    let run = sandbox.prepare(&HAND).start();
    wait_for_words(&sandbox);

    let steer = sandbox.ork(&["run", "steer", "1", "New", "plan."]);
    assert_eq!(steer.code, Some(1), "{}", steer.stderr);
    assert!(steer.stderr.contains("run 1 failed: could not start it:"));
    assert!(!sandbox.ork_home().join("runs/1/addition.md").exists());
    assert!(sandbox.ork_home().join("runs/1/addition.taken").exists());
    assert_eq!(run.finish().code, Some(1));
}

#[test]
fn second_text_sent_during_first_handover_arrives_too() {
    let sandbox = Sandbox::new();
    let (seen1, seen2, turn2) = (
        sandbox.path("seen-1"),
        sandbox.path("seen-2"),
        sandbox.path("turn-2"),
    );
    let work = format!(
        "case \"$*\" in *resume*)\n\
         if [ ! -e '{}' ]; then\n\
         /bin/cp '{}' '{}'; echo > '{}'\n\
         trap 'exit 1' INT\n{}\nwhile :; do /bin/sleep 0.05; done\n\
         fi\n\
         /bin/cp '{}' '{}'\n{}\nexit 0;; esac\n\
         trap '/bin/sleep 0.8; exit 1' INT\n{}\nwhile :; do /bin/sleep 0.05; done",
        turn2.display(),
        sandbox.path("input").display(),
        seen1.display(),
        turn2.display(),
        print(&turn_start("Turn two.")),
        sandbox.path("input").display(),
        seen2.display(),
        print(WORKERS[1].2),
        print(&turn_start("Turn one.")),
    );
    install(&sandbox, "codex", &work);

    let run = sandbox.prepare(&HAND).start();
    wait_for_words(&sandbox);

    let first = sandbox
        .prepare(&["run", "steer", "1", "First", "note."])
        .start();
    wait_until("first addition claimed", || {
        sandbox.ork_home().join("runs/1/addition.taken").exists()
    });
    let second = sandbox
        .prepare(&["run", "steer", "1", "Second", "note."])
        .start();

    let taken = "run 1 was interrupted, and goes on with that\n";
    let r1 = first.finish();
    let r2 = second.finish();
    assert_eq!((r1.code, r1.stderr.as_str()), (Some(0), taken));
    assert_eq!((r2.code, r2.stderr.as_str()), (Some(0), taken));
    let done = run.finish();
    assert_eq!((done.code, done.stdout.as_str()), (Some(0), "ANSWER\n"));
    assert!(fs::read_to_string(seen1).unwrap().ends_with("First note."));
    assert!(fs::read_to_string(seen2).unwrap().ends_with("Second note."));
}

#[test]
fn unrenamable_run_directory_logs_once_and_does_not_interrupt_worker() {
    let sandbox = Sandbox::new();
    let (stopped, release) = (sandbox.path("stopped"), sandbox.path("release"));
    let work = format!(
        "trap 'echo > \"{}\"; exit 1' INT\n{}\n\
         while [ ! -e '{}' ]; do /bin/sleep 0.05; done\n{}",
        stopped.display(),
        print(&turn_start("Working.")),
        release.display(),
        print(WORKERS[1].2),
    );
    install(&sandbox, "codex", &work);

    let run = sandbox.prepare(&HAND).start();
    wait_for_words(&sandbox);

    let run_dir = sandbox.ork_home().join("runs/1");
    let addition = run_dir.join("addition.md");
    // A directory in its place, unlike rights that are taken away and given back, leaves no moment in
    // which the worker can claim it.
    let taken = run_dir.join("addition.taken");
    fs::create_dir(&taken).unwrap();
    fs::write(&addition, "Cannot rename this").unwrap();
    sleep(Duration::from_millis(350));
    fs::remove_file(&addition).unwrap();
    fs::remove_dir(&taken).unwrap();
    fs::write(&release, "").unwrap();

    let done = run.finish();
    assert_eq!(
        (done.code, done.stdout.as_str()),
        (Some(0), "Working.\n\nANSWER\n")
    );
    assert!(!stopped.exists());
    let log = fs::read_to_string(run_dir.join("log.txt")).unwrap();
    let errors: Vec<_> = log
        .lines()
        .filter(|line| line.contains("! could not claim addition.md:"))
        .collect();
    assert_eq!(errors.len(), 1, "{log}");
}

#[test]
fn dead_supervisor_with_living_watcher_takes_back_addition_and_errors() {
    let sandbox = Sandbox::new();
    let work = format!(
        "trap '' INT\n{}\ni=0; while [ $((i += 1)) -le 75 ]; do /bin/sleep 0.1; done",
        print(&turn_start("Stuck.")),
    );
    install(&sandbox, "codex", &work);

    let run = sandbox.prepare(&HAND).start();
    wait_for_words(&sandbox);
    drop(run);

    let steer = sandbox.ork(&["run", "steer", "1", "Anyone", "home?"]);
    assert_eq!(steer.code, Some(1), "{}", steer.stderr);
    assert!(
        steer
            .stderr
            .contains("run 1 did not take it; it was not delivered"),
        "{}",
        steer.stderr
    );
    assert!(!sandbox.ork_home().join("runs/1/addition.md").exists());
}

#[test]
fn resumed_cli_that_ends_at_once_without_output_is_not_delivered() {
    let sandbox = Sandbox::new();
    let work = format!(
        "case \"$*\" in *resume*) exit 0;; esac\n\
         trap 'exit 1' INT\n{}\nwhile :; do /bin/sleep 0.05; done",
        print(&turn_start("I look.")),
    );
    install(&sandbox, "codex", &work);

    let run = sandbox.prepare(&HAND).start();
    wait_for_words(&sandbox);

    let steer = sandbox.ork(&["run", "steer", "1", "Lost", "note."]);
    assert_eq!(steer.code, Some(1), "{}", steer.stderr);
    assert!(
        steer
            .stderr
            .contains("run 1 failed: it ended without a word"),
        "{}",
        steer.stderr
    );
    assert!(sandbox.ork_home().join("runs/1/addition.taken").exists());
    assert_eq!(run.finish().code, Some(1));
}

#[test]
fn claimed_addition_with_no_output_after_twelve_seconds_reports_interrupting() {
    let sandbox = Sandbox::new();
    let work = format!(
        "case \"$*\" in *resume*)\n/bin/sleep 3\n{}\nexit 0;; esac\n\
         trap '' INT; trap 'exit 1' TERM\n{}\nwhile :; do /bin/sleep 0.1; done",
        print(WORKERS[1].2),
        print(&turn_start("I look.")),
    );
    install(&sandbox, "codex", &work);

    let run = sandbox.prepare(&HAND).start();
    wait_for_words(&sandbox);

    let steer = sandbox
        .prepare(&["run", "steer", "1", "Slow", "note."])
        .start();
    sleep(Duration::from_secs(6));
    let steer = steer.finish();
    let expected = "run 1: the agent is being interrupted, and gets this when it goes on\n";
    assert_eq!((steer.code, steer.stderr.as_str()), (Some(0), expected));

    let done = run.finish();
    assert_eq!((done.code, done.stdout.as_str()), (Some(0), "ANSWER\n"));
    assert!(call(&sandbox).input.ends_with("Slow note."));
    assert!(!sandbox.ork_home().join("runs/1/addition.taken").exists());
}

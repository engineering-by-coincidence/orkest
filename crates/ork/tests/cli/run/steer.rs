//! Steering confirmation after the resumed CLI starts, spawn failures, and slow shutdown waiting.

use crate::support::{Sandbox, wait_until};
use crate::worker::{WORKERS, call, install, print, wait_for_words};

const HAND: [&str; 7] = ["run", "--harness", "codex", "--model", "m-1", "Fix", "it."];

#[test]
fn steering_hears_when_the_resumed_cli_cannot_start() {
    let sandbox = Sandbox::new();
    let bin = sandbox.path("bin/codex");
    let start = WORKERS[1]
        .2
        .replace("ANSWER", "I look.")
        .trim_end_matches(r#"{"type":"turn.completed"}"#)
        .to_owned();
    let script = format!(
        "[ \"$ORK_RUN\" = quota ] && exit 1\n\
         /bin/cat > /dev/null\n\
         trap 'printf \"#!/nowhere\\n\" > \"{}\"; exit 1' INT\n\
         {}\n\
         while :; do /bin/sleep 0.05; done",
        bin.display(),
        print(&start),
    );
    sandbox.script("bin/codex", &script);

    let run = sandbox.prepare(&HAND).start();
    wait_for_words(&sandbox);

    let steer = sandbox.ork(&["run", "steer", "1", "New", "plan."]);
    assert_eq!(steer.code, Some(1), "{}", steer.stderr);
    assert!(
        steer.stderr.contains("run 1 failed: could not start it:"),
        "{}",
        steer.stderr
    );
    assert!(!sandbox.ork_home().join("runs/1/addition.md").exists());
    assert_eq!(run.finish().code, Some(1));
}

#[test]
fn steering_reports_waiting_on_timeout_and_still_delivers_when_ready() {
    let sandbox = Sandbox::new();
    let answer = WORKERS[1].2;
    let start = answer
        .replace("ANSWER", "I look.")
        .trim_end_matches(r#"{"type":"turn.completed"}"#)
        .to_owned();
    // Ignore INT for ~5.6 seconds (past the 5-second steer wait) before exiting Turn 1.
    let work = format!(
        "case \"$*\" in *resume*)\n{}\nexit 0;; esac\n\
         trap '/bin/sleep 5.6; exit 1' INT\n\
         {}\n\
         while :; do /bin/sleep 0.05; done",
        print(answer),
        print(&start),
    );
    install(&sandbox, "codex", &work);

    let run = sandbox.prepare(&HAND).start();
    wait_for_words(&sandbox);

    let steer = sandbox.ork(&["run", "steer", "1", "Delayed", "note."]);
    let expected = "run 1 has not taken it yet; it is still waiting and will be delivered\n";
    assert_eq!((steer.code, steer.stderr.as_str()), (Some(0), expected));
    assert!(sandbox.ork_home().join("runs/1/addition.md").exists());

    let finished = run.finish();
    assert_eq!(
        (finished.code, finished.stdout.as_str()),
        (Some(0), "ANSWER\n")
    );
    let resumed = call(&sandbox);
    assert!(resumed.words.contains("resume s-1"), "{}", resumed.words);
    assert!(
        resumed.input.ends_with("Delayed note."),
        "{}",
        resumed.input
    );
    wait_until("addition consumed", || {
        !sandbox.ork_home().join("runs/1/addition.md").exists()
    });
}

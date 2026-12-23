//! ork gate.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::support::{Invocation, Running, Sandbox, wait_until};

const SHELL: &str = "/bin/sh";

/// Says that it started, then stays until a file named release appears. It gives up on its own.
const HOLD: &str = "echo > started; n=0; \
    until [ -e release ] || [ $n -gt 500 ]; do /bin/sleep 0.01; n=$((n + 1)); done";

/// Puts a script in the gate, which takes it for a check because of its name.
fn gated(sandbox: &Sandbox, script: &str) -> Invocation {
    fs::write(sandbox.path("check.sh"), script).expect("the script can be written");
    sandbox.prepare(&["gate", "--", SHELL, "check.sh"])
}

/// Starts a second command and waits until it is in the queue. Its notes go to a file, so that
/// they can be read while it waits.
fn queue_second(sandbox: &Sandbox) -> Running {
    fs::write(sandbox.path("check-2.sh"), "echo > second").expect("the script can be written");
    let script = "exec \"$0\" gate -- /bin/sh check-2.sh 2> notes";
    let ork = env!("CARGO_BIN_EXE_ork");
    let second = sandbox.program(SHELL, &["-c", script, ork]).start();
    wait_until("the second command to queue", || {
        notes(sandbox).ends_with('\n')
    });
    second
}

fn notes(sandbox: &Sandbox) -> String {
    fs::read_to_string(sandbox.path("notes")).unwrap_or_default()
}

fn logs(sandbox: &Sandbox) -> Vec<PathBuf> {
    fs::read_dir(sandbox.ork_home().join("gate/logs"))
        .expect("the log directory exists")
        .map(|entry| entry.expect("the entry is readable").path())
        .collect()
}

#[test]
fn the_exit_code_is_the_commands_own() {
    let sandbox = Sandbox::new();
    let code = |script: &str| gated(&sandbox, script).run().code;
    assert_eq!(code("exit 0"), Some(0));
    assert_eq!(code("exit 3"), Some(3));
    assert_eq!(code("kill -9 $$"), Some(137));
}

#[test]
fn a_command_can_have_assignments_in_front() {
    let sandbox = Sandbox::new();
    fs::write(sandbox.path("check.sh"), "echo \"$CI, $NAME\"").unwrap();
    let command = ["gate", "--", "CI=1", "NAME=two words", SHELL, "check.sh"];
    let run = sandbox.ork(&command);
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), "1, two words\n"));
}

#[test]
fn a_command_that_does_not_exist_is_reported_as_a_shell_would() {
    let run = Sandbox::new().ork(&["gate", "--", "vitest", "run"]);
    assert_eq!(run.code, Some(127));
    assert!(run.stderr.contains("vitest"), "{}", run.stderr);
}

#[test]
fn only_a_check_that_ends_is_let_in() {
    let sandbox = Sandbox::new();
    for command in [
        &[SHELL, "-c", "echo ran"][..],
        &["/bin/echo", "ran"],
        &["vitest", "--watch"],
        &["env", "CI=1", "git", "push"],
    ] {
        let arguments = [&["gate", "--"], command].concat();
        let outside = sandbox.ork(&arguments);
        let inside = sandbox.prepare(&arguments).env("ORK_GATE_HELD", "1").run();
        for run in [outside, inside] {
            assert_eq!(run.code, Some(1), "{command:?}: {}", run.stdout);
            assert_eq!(run.stdout, "", "{command:?}");
            assert!(run.stderr.contains(&command.join(" ")), "{}", run.stderr);
        }
    }
    assert!(!sandbox.ork_home().exists());
}

#[test]
fn a_missing_command_is_a_usage_error() {
    assert_eq!(Sandbox::new().ork(&["gate"]).code, Some(2));
}

#[test]
fn output_is_shown_and_kept() {
    let sandbox = Sandbox::new();
    let run = gated(&sandbox, "/bin/cat; echo oops >&2")
        .input("typed\n")
        .run();
    assert_eq!(run.stdout, "typed\n");
    let logs = logs(&sandbox);
    assert_eq!(logs.len(), 1);
    assert_eq!(
        run.stderr,
        format!("oops\ngate: the full output is in {}\n", logs[0].display())
    );
    let log = fs::read_to_string(&logs[0]).unwrap();
    assert!(log.contains("typed\n") && log.contains("oops\n"), "{log}");
}

#[test]
fn a_second_command_waits_for_the_first() {
    let sandbox = Sandbox::new();
    let first = gated(&sandbox, HOLD).start();
    wait_until("the first command", || sandbox.path("started").exists());

    let second = queue_second(&sandbox);
    let notes = notes(&sandbox);
    assert!(notes.starts_with("gate: waiting for \"/bin/sh check.sh\" in /"));
    assert!(notes.ends_with(&format!("(process {})\n", first.id())));
    assert!(!sandbox.path("second").exists());
    let status = || sandbox.ork(&["status"]).stdout;
    let inside = notes.replace("waiting for ", "");
    assert!(status().ends_with(&inside), "{}", status());

    fs::write(sandbox.path("release"), "").unwrap();
    assert_eq!(first.finish().code, Some(0));
    assert_eq!(second.finish().code, Some(0));
    assert!(sandbox.path("second").exists());
}

#[test]
fn a_killed_holder_does_not_keep_the_gate_shut() {
    let sandbox = Sandbox::new();
    let first = gated(&sandbox, HOLD).start();
    wait_until("the first command", || sandbox.path("started").exists());
    drop(first);
    let run = gated(&sandbox, "echo in").run();
    fs::write(sandbox.path("release"), "").unwrap();
    assert_eq!(run.stdout, "in\n", "{}", run.stderr);
}

#[test]
fn a_background_process_does_not_keep_the_gate_shut() {
    let sandbox = Sandbox::new();
    // It outlives the time limit of a test, so waiting for it would fail.
    let run = gated(&sandbox, "/bin/sleep 12 & echo done").run();
    assert_eq!(run.code, Some(0));
    assert_eq!(run.stdout, "done\n");
}

#[test]
fn a_gated_command_can_use_the_gate_itself() {
    let sandbox = Sandbox::new();
    let script = "exec \"$1\" gate -- /bin/sh check-2.sh";
    fs::write(sandbox.path("check.sh"), script).unwrap();
    fs::write(sandbox.path("check-2.sh"), "echo inner").unwrap();
    let ork = env!("CARGO_BIN_EXE_ork");
    let run = sandbox.ork(&["gate", "--", SHELL, "check.sh", ork]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout, "inner\n");
    assert_eq!(logs(&sandbox).len(), 1);
}

#[test]
fn a_broken_gate_does_not_stop_the_command() {
    let sandbox = Sandbox::new();
    let file = sandbox.path("file");
    fs::write(&file, "").unwrap();
    let run = gated(&sandbox, "echo ran").env("ORK_HOME", &file).run();
    assert_eq!(run.code, Some(0));
    assert_eq!(run.stdout, "ran\n");
    let lock = file.join("gate/lock");
    let note = format!("gate: running without a turn: {}: ", lock.display());
    assert!(run.stderr.starts_with(&note), "{}", run.stderr);
}

/// Leaves the gate of the sandbox as a command sees it whose own sandbox forbids writing there.
fn forbid_writing(sandbox: &Sandbox) {
    let gate = sandbox.ork_home().join("gate");
    fs::create_dir_all(&gate).expect("the gate's directory can be created");
    fs::write(gate.join("lock"), "").expect("the lock file can be created");
    for (path, mode) in [(gate.join("lock"), 0o400), (gate, 0o500)] {
        fs::set_permissions(path, PermissionsExt::from_mode(mode))
            .expect("the permissions can be changed");
    }
}

#[test]
fn a_lock_that_can_only_be_read_still_keeps_others_out() {
    let sandbox = Sandbox::new();
    forbid_writing(&sandbox);
    let first = gated(&sandbox, HOLD).start();
    wait_until("the first command", || sandbox.path("started").exists());

    let second = queue_second(&sandbox);
    assert_eq!(notes(&sandbox), "gate: waiting for another command\n");
    assert!(!sandbox.path("second").exists());

    fs::write(sandbox.path("release"), "").unwrap();
    let first = first.finish();
    assert_eq!((first.code, first.stderr.as_str()), (Some(0), ""));
    assert_eq!(second.finish().code, Some(0));
    assert!(sandbox.path("second").exists());
}

#[test]
fn only_recent_logs_are_kept() {
    let sandbox = Sandbox::new();
    let directory = sandbox.ork_home().join("gate/logs");
    fs::create_dir_all(&directory).unwrap();
    for index in 0..45 {
        fs::write(directory.join(format!("{index:012}-1.log")), "").unwrap();
    }
    let run = gated(&sandbox, "echo newest").run();
    let kept = logs(&sandbox);
    assert_eq!(kept.len(), 40);
    assert!(!directory.join("000000000005-1.log").exists());
    assert!(directory.join("000000000006-1.log").exists());
    let named = run.stderr.trim_end().rsplit(' ').next().unwrap();
    assert!(kept.iter().any(|path| path == Path::new(named)));
}

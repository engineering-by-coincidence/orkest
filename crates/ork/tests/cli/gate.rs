//! ork gate.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use crate::support::{Invocation, Running, Sandbox, wait_until};

const SHELL: &str = "/bin/sh";

/// Says that it started, then stays until a file named release appears or the sandbox is gone.
const HOLD: &str = "echo > started; \
    until [ -e release ] || [ ! -e check.sh ]; do /bin/sleep 0.01; done";

/// Stays without a word for as long as the sandbox is there.
const STAY: &str = "while [ -e check.sh ]; do /bin/sleep 0.1; done";

/// Puts a script in the gate, which takes it for a check because of its name.
fn gated(sandbox: &Sandbox, script: &str) -> Invocation {
    fs::write(sandbox.path("check.sh"), script).expect("the script can be written");
    sandbox.prepare(&["gate", "--", SHELL, "check.sh"])
}

/// Starts a line for a shell that calls ork "$0".
fn in_shell(sandbox: &Sandbox, line: &str) -> Running {
    let ork = env!("CARGO_BIN_EXE_ork");
    sandbox.program(SHELL, &["-c", line, ork]).start()
}

/// Starts a second command, which lists the files it finds, and waits until it is in the queue. Its
/// notes go to a file, so that they can be read while it waits.
fn queue_second(sandbox: &Sandbox) -> Running {
    fs::write(sandbox.path("check-2.sh"), "/bin/ls > second").expect("the script can be written");
    let second = in_shell(sandbox, "exec \"$0\" gate -- /bin/sh check-2.sh 2> notes");
    wait_until("the second command to queue", || {
        notes(sandbox).ends_with('\n')
    });
    second
}

fn notes(sandbox: &Sandbox) -> String {
    fs::read_to_string(sandbox.path("notes")).unwrap_or_default()
}

fn is_free(sandbox: &Sandbox) -> bool {
    sandbox.ork(&["status"]).stdout.ends_with("gate: free\n")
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
fn the_option_of_the_previous_tool_changes_nothing() {
    let sandbox = Sandbox::new();
    fs::write(sandbox.path("check.sh"), "exit 3").unwrap();
    let run = sandbox.ork(&["gate", "--heavy", "--", SHELL, "check.sh"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    let help = sandbox.ork(&["gate", "--help"]);
    assert!(!help.stdout.contains("--heavy"));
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
        &["npm", "run", "deploy:test"],
        &["npm", "install-test"],
        &["uv", "run", "playwright", "install"],
        &["gradle", "-t", "test"],
        &["tox"],
        &["cargo", "nextest", "self", "update"],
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
fn mixed_goals_are_refused_and_name_the_offending_goal() {
    let sandbox = Sandbox::new();
    for (command, bad) in [
        (&["make", "-s", "deploy", "test"][..], "`deploy`"),
        (&["make", "test", "install"], "`install`"),
        (&["mvn", "clean", "test", "install"], "`install`"),
        (&["gradle", "test", "publish"], "`publish`"),
        (&["npx", "turbo", "run", "test", "deploy"], "`deploy`"),
        (&["nx", "run-many", "-t", "test", "deploy"], "`deploy`"),
    ] {
        let arguments = [&["gate", "--"], command].concat();
        let run = sandbox.ork(&arguments);
        assert_eq!(
            (run.code, run.stdout.as_str()),
            (Some(1), ""),
            "{command:?}"
        );
        assert!(run.stderr.contains(bad), "{bad}: {}", run.stderr);
        assert!(
            run.stderr.contains("--option=value"),
            "{command:?}: {}",
            run.stderr
        );
        assert!(
            run.stderr.contains(&command.join(" ")),
            "{command:?}: {}",
            run.stderr
        );
    }
    assert!(!sandbox.ork_home().exists());
}

#[test]
fn a_second_command_waits_for_the_first_and_sees_no_assignments_or_arguments() {
    let sandbox = Sandbox::new();
    fs::write(sandbox.path("check.sh"), HOLD).unwrap();
    let first = sandbox
        .prepare(&[
            "gate", "--", "API_KEY=secret-token", SHELL, "check.sh", "--password=top-secret",
        ])
        .start();
    wait_until("the first command", || sandbox.path("started").exists());

    let second = queue_second(&sandbox);
    let notes = notes(&sandbox);
    assert!(
        notes.starts_with("gate: waiting for \"check.sh\" in /"),
        "{notes}"
    );
    assert!(notes.ends_with(&format!("(process {})\n", first.id())));
    assert!(!notes.contains("secret"), "{notes}");
    assert!(!sandbox.path("second").exists());
    let status = sandbox.ork(&["status"]).stdout;
    let status_json = sandbox.ork(&["status", "--json"]).stdout;
    let inside = notes.replace("waiting for ", "");
    assert!(status.ends_with(&inside), "{status}");
    assert!(!status.contains("secret") && !status_json.contains("secret"));

    fs::write(sandbox.path("release"), "").unwrap();
    assert_eq!(first.finish().code, Some(0));
    assert_eq!(second.finish().code, Some(0));
    assert!(sandbox.path("second").exists());
    assert!(is_free(&sandbox));
}

#[test]
fn the_gate_stays_shut_until_the_command_of_a_killed_holder_has_ended() {
    let kill = |signal| {
        let sandbox = Sandbox::new();
        let script = format!("trap 'echo > told' HUP INT TERM; {HOLD}; echo > ended");
        let first = gated(&sandbox, &script).start();
        wait_until("the first command", || sandbox.path("started").exists());
        let id = first.id().to_string();
        let kill = sandbox.program("/bin/kill", &[signal, &id]).run();
        assert_eq!((kill.code, first.finish().code), (Some(0), None));
        let second = queue_second(&sandbox);
        // The first command may need a moment to end by itself, and nobody tells it to in that time.
        thread::sleep(Duration::from_millis(500));
        assert!(!sandbox.path("second").exists(), "{signal}");
        fs::write(sandbox.path("release"), "").unwrap();
        assert_eq!(second.finish().code, Some(0));
        let found = fs::read_to_string(sandbox.path("second")).unwrap();
        let is_right = found.contains("ended") && !found.contains("told");
        assert!(is_right, "{signal}: {found}");
    };
    thread::scope(|scope| {
        for signal in ["-HUP", "-INT", "-TERM", "-KILL"] {
            scope.spawn(move || kill(signal));
        }
    });
}

#[test]
fn a_signal_to_the_whole_group_does_not_open_the_gate() {
    let sandbox = Sandbox::new();
    // Like Ctrl-C. Here the command sends the signals, once ork has had a moment to get ready.
    let signals = "/bin/sleep 0.5; for signal in HUP INT QUIT TERM; do kill -$signal 0; done";
    let script = format!("trap '' HUP INT QUIT TERM; {signals}; {HOLD}; echo > ended");
    let first = gated(&sandbox, &script).in_own_group().start();
    assert_eq!(first.finish().code, None);
    let second = queue_second(&sandbox);
    fs::write(sandbox.path("release"), "").unwrap();
    assert_eq!(second.finish().code, Some(0));
    let found = fs::read_to_string(sandbox.path("second")).unwrap();
    assert!(found.contains("ended"), "{found}");
}

#[test]
fn a_command_that_goes_on_without_its_holder_is_ended() {
    let sandbox = Sandbox::new();
    // What it leaves in the background does not count.
    let script = format!("{STAY} & trap 'echo told > told; exit' TERM; echo $$ > started; {STAY}");
    let first = gated(&sandbox, &script).start();
    wait_until("the first command", || sandbox.path("started").exists());
    drop(first);
    let script = "read -r first < started; kill -0 $first || /bin/cat told";
    let run = gated(&sandbox, script).run();
    assert_eq!(run.stdout, "told\n", "{}", run.stderr);
}

#[test]
fn a_background_process_does_not_keep_the_gate_shut() {
    // None of them ends by itself, so waiting for it would fail.
    let runs = [
        STAY,
        "while :; do echo more; /bin/sleep 0.1; done",
        "/usr/bin/yes",
    ]
    .map(|left| {
        let sandbox = Sandbox::new();
        let run = gated(&sandbox, &format!("{left} & echo done")).start();
        (sandbox, run)
    });
    for (sandbox, run) in runs {
        let run = run.finish();
        assert_eq!(run.code, Some(0));
        assert!(run.stdout.contains("done\n"));
        assert!(is_free(&sandbox));
    }
}

// Fill the reader's pipe but let the command finish through the upstream pipe.
// Linux can give a busy user smaller pipes. Other platforms keep the usual load.
fn slow_reader_text() -> String {
    #[cfg(target_os = "linux")]
    let bytes = {
        let (reader, _writer) = std::io::pipe().expect("open a pipe");
        let capacity = rustix::pipe::fcntl_getpipe_size(reader).expect("measure the pipe");
        capacity + capacity / 2
    };
    #[cfg(not(target_os = "linux"))]
    let bytes: usize = 102_000;

    // Numbered lines that do not fit evenly reveal gaps or reordering.
    (1..=bytes.div_ceil(85))
        .map(|n| format!("{n:084}\n"))
        .collect::<Vec<_>>()
        .concat()
}

#[test]
fn a_slow_reader_gets_everything_and_does_not_keep_the_gate_shut() {
    let sandbox = Sandbox::new();
    let read = |path: &Path| fs::read_to_string(path).unwrap();
    let text = slow_reader_text();
    fs::write(sandbox.path("text"), &text).unwrap();
    let script = "echo tests; /bin/cat text; echo > ended; exit 3";
    fs::write(sandbox.path("check.sh"), script).unwrap();
    let ork = "\"$0\" gate -- /bin/sh check.sh; echo $? > code";
    // What is in the pipe when it begins to read goes to a file as well.
    let reader = format!("{HOLD}; /bin/dd bs=65536 count=1 > begin 2> /dev/null; /bin/cat begin -");
    let run = in_shell(&sandbox, &format!("{{ {ork}; }} | {{ {reader}; }}"));
    wait_until("the command to end", || sandbox.path("ended").exists());
    // Longer than ork waits for more output.
    thread::sleep(Duration::from_millis(1200));
    assert!(is_free(&sandbox));
    assert!(!sandbox.path("code").exists());
    let log = &logs(&sandbox)[0];
    let kept = read(log);

    fs::write(sandbox.path("release"), "").unwrap();
    for output in [run.finish().stdout, read(log)] {
        let is_whole = output == format!("tests\n{text}");
        assert!(is_whole, "only {} bytes", output.len());
    }
    assert_eq!(read(&sandbox.path("code")), "3\n");
    // The log does not wait for the reader.
    assert!(kept.starts_with(&read(&sandbox.path("begin"))));
}

#[test]
fn late_output_still_comes_when_the_reader_was_slow() {
    let sandbox = Sandbox::new();
    fs::write(
        sandbox.path("text"),
        "more than a pipe holds\n".repeat(4000),
    )
    .unwrap();
    // What stays in the background says one more thing after the reader has gone on.
    let late = format!("{{ /bin/cat text; {HOLD}; /bin/sleep 0.2; echo late; }} &");
    fs::write(sandbox.path("check.sh"), late).unwrap();
    let line = format!("\"$0\" gate -- /bin/sh check.sh | {{ {HOLD}; /bin/cat; }}");
    let run = in_shell(&sandbox, &line);
    wait_until("the reader", || sandbox.path("started").exists());
    // Longer than ork waits for more output.
    thread::sleep(Duration::from_millis(1200));
    fs::write(sandbox.path("release"), "").unwrap();
    assert!(run.finish().stdout.ends_with("late\n"));
}

#[test]
fn a_slow_reader_of_one_stream_does_not_keep_the_other_one_open() {
    let sandbox = Sandbox::new();
    let text = slow_reader_text();
    fs::write(sandbox.path("text"), &text).unwrap();
    // What stays in the background has 200 MB for the other stream, and notes that it was cut off.
    let flood = "/bin/dd if=/dev/zero bs=4096 count=50000 >&2 2> /dev/null || echo > cut";
    let left = format!("until [ -e ended ]; do /bin/sleep 0.01; done; {flood}");
    let script = format!("{{ {left}; }} & /bin/cat text; echo > ended");
    fs::write(sandbox.path("check.sh"), script).unwrap();
    let ork = "\"$0\" gate -- /bin/sh check.sh 2> /dev/null";
    let run = in_shell(&sandbox, &format!("{ork} | {{ {HOLD}; /bin/cat; }}"));
    wait_until("the other stream to end", || sandbox.path("cut").exists());
    fs::write(sandbox.path("release"), "").unwrap();
    assert_eq!(run.finish().stdout.len(), text.len());
}

#[test]
fn lines_keep_their_order_when_both_streams_lead_to_one_place() {
    let sandbox = Sandbox::new();
    let script =
        "n=0; while [ $n -lt 50 ]; do n=$((n + 1)); echo \"test $n\" >&2; echo \"ok $n\"; done";
    fs::write(sandbox.path("check.sh"), script).unwrap();
    let run = in_shell(&sandbox, "exec \"$0\" gate -- /bin/sh check.sh 2>&1").finish();
    let expected: Vec<_> = (1..=50).map(|n| format!("test {n}\nok {n}\n")).collect();
    let expected = expected.concat();
    let log = &logs(&sandbox)[0];
    let note = format!("gate: the full output is in {}\n", log.display());
    assert_eq!(run.stdout, expected.clone() + &note);
    assert_eq!(fs::read_to_string(log).unwrap(), expected);
}

#[test]
fn a_gated_command_can_use_the_gate_itself() {
    let inner = |sandbox: &Sandbox| {
        for (name, next) in [("check.sh", "check-2.sh"), ("check-2.sh", "check-3.sh")] {
            let script = format!("exec \"$1\" gate -- /bin/sh {next} \"$1\"");
            fs::write(sandbox.path(name), script).unwrap();
        }
        fs::write(sandbox.path("check-3.sh"), "echo inner").unwrap();
        let ork = env!("CARGO_BIN_EXE_ork");
        let run = sandbox.ork(&["gate", "--", SHELL, "check.sh", ork]);
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        assert_eq!(run.stdout, "inner\n");
    };
    let sandbox = Sandbox::new();
    inner(&sandbox);
    assert_eq!(logs(&sandbox).len(), 1);

    let sandbox = Sandbox::new();
    forbid_writing(&sandbox);
    inner(&sandbox);
}

#[test]
fn a_command_that_only_claims_to_be_inside_takes_its_turn() {
    let sandbox = Sandbox::new();
    let first = gated(&sandbox, HOLD).start();
    wait_until("the first command", || sandbox.path("started").exists());
    fs::write(sandbox.path("check-2.sh"), "echo > second").unwrap();
    let second = "ORK_GATE_HELD=1 \"$0\" gate -- /bin/sh check-2.sh 2> notes";
    let second = in_shell(&sandbox, second);
    wait_until("a note", || notes(&sandbox).ends_with('\n'));
    let note = notes(&sandbox);
    assert!(note.starts_with("gate: waiting for "), "{note}");
    assert!(!sandbox.path("second").exists());

    fs::write(sandbox.path("release"), "").unwrap();
    assert_eq!(first.finish().code, Some(0));
    assert_eq!(second.finish().code, Some(0));
    assert_eq!(logs(&sandbox).len(), 2);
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
    // The clock may have been set back, so that the others seem to be newer.
    for first in [0, 999_999_999_000_u64] {
        let sandbox = Sandbox::new();
        let directory = sandbox.ork_home().join("gate/logs");
        fs::create_dir_all(&directory).unwrap();
        let log = |index| directory.join(format!("{:012}-1.log", first + index));
        for index in 0..45 {
            fs::write(log(index), "").unwrap();
        }
        let run = gated(&sandbox, "echo newest").run();
        let kept = logs(&sandbox);
        assert_eq!(kept.len(), 40);
        assert!(!log(5).exists());
        assert!(log(6).exists());
        let named = run.stderr.trim_end().rsplit(' ').next().unwrap();
        assert!(kept.iter().any(|path| path == Path::new(named)));
    }
}

//! What the gate notes about the commands of a worker, for those who look on at its run.

use std::fs;

use ork_delegation::{Live, Mark, Standing, State, Step, Story, What};
use ork_gate::Gate;

use super::HAND;
use super::events::{events, overview};
use crate::support::{Run, Running, Sandbox, wait_until};
use crate::worker::{WORKERS, codex, print};

const ORK: &str = env!("CARGO_BIN_EXE_ork");

/// Starts something, and stays until there is a file "release".
const HOLD: &str = "echo > started; until [ -e ../release ]; do /bin/sleep 0.01; done";

const CHECK: &str = "/bin/sh check.sh";

/// What the gate calls that.
const NAME: &str = "check.sh";

/// Codex, which does this and notes how it went, and then answers.
fn working(command: &str) -> Sandbox {
    let begin = r#"{"type":"thread.started","thread_id":"s-1"}"#;
    let answer = print(WORKERS[1].2);
    codex(&format!(
        "{}\n{command} 2> notes\necho $? > code\n{answer}",
        print(begin)
    ))
}

/// Codex, which puts the script "check.sh" of its directory into the gate.
fn checking(options: &str) -> Sandbox {
    working(&format!("'{ORK}' gate {options} -- {CHECK}"))
}

fn check(sandbox: &Sandbox, script: &str) {
    fs::write(sandbox.path("check.sh"), script).expect("the script can be written");
}

/// Starts a worker in a directory of its own, whose check does this.
fn start(sandbox: &Sandbox, directory: &str, script: &str) -> Running {
    let place = sandbox.path(directory);
    fs::create_dir(&place).expect("the directory can be created");
    fs::write(place.join("check.sh"), script).expect("the script can be written");
    let run = [&HAND[..], &["--in", directory]].concat();
    sandbox.prepare(&run).start()
}

/// The commands of a run with what the gate did with them.
fn steps(sandbox: &Sandbox, run: u32) -> Vec<(String, Step)> {
    let events = events(sandbox, run).into_iter();
    let jobs = events.filter_map(|event| match event.what {
        What::Job(job) => Some((job.command, job.step)),
        _ => None,
    });
    jobs.collect()
}

fn check_steps(steps: &[Step]) -> Vec<(String, Step)> {
    steps.iter().map(|step| (NAME.to_owned(), *step)).collect()
}

/// Everything that is in the gate, whoever it belongs to.
fn live(sandbox: &Sandbox) -> Vec<Live> {
    let inside = Gate::new(&sandbox.ork_home()).inside();
    let inside = inside.expect("the gate can be read");
    let running = [inside.holder, inside.companion].into_iter().flatten();
    let running = running.map(|holder| (holder.pid, None));
    let waiting = inside.queue.into_iter();
    let waiting = waiting.map(|it| (it.holder.pid, Some(it.reason)));
    let all = running.chain(waiting);
    all.map(|(pid, waits_for)| Live { pid, waits_for })
        .collect()
}

fn state(sandbox: &Sandbox, run: u32) -> State {
    overview(sandbox, run, &live(sandbox)).state
}

fn assert_answered(run: &Run) {
    assert_eq!(
        (run.code, run.stdout.as_str()),
        (Some(0), "ANSWER\n"),
        "{}",
        run.stderr
    );
}

#[test]
fn two_runs_at_a_time_have_only_their_own_commands() {
    let sandbox = checking("--exclusive");
    let first = start(&sandbox, "one", HOLD);
    wait_until("the first check", || sandbox.path("one/started").exists());
    let second = start(&sandbox, "two", "exit 3");
    let command = NAME.to_owned();
    let record = sandbox.ork_home().join("runs/2/record.json");
    wait_until("the second run", || record.exists());
    wait_until("the second check", || {
        matches!(state(&sandbox, 2), State::Queued { .. })
    });
    let State::Queued {
        command: waiting,
        reason,
    } = state(&sandbox, 2)
    else {
        panic!("it still waits");
    };
    assert_eq!((&waiting, reason.is_empty()), (&command, false));
    assert_eq!(state(&sandbox, 1), State::Checking { command });
    assert_eq!(steps(&sandbox, 1), check_steps(&[Step::Started]));
    assert_eq!(steps(&sandbox, 2), check_steps(&[Step::Queued]));

    fs::write(sandbox.path("release"), "").unwrap();
    for run in [first, second] {
        assert_answered(&run.finish());
    }
    let [passed, failed] = [Step::Passed, Step::Failed];
    assert_eq!(steps(&sandbox, 1), check_steps(&[Step::Started, passed]));
    let expected = check_steps(&[Step::Queued, Step::Started, failed]);
    assert_eq!(steps(&sandbox, 2), expected);
    assert_eq!(fs::read_to_string(sandbox.path("two/code")).unwrap(), "3\n");
}

/// How the checks of the first run ended, as its overview shows them.
fn marks(sandbox: &Sandbox) -> Vec<Mark> {
    let points = overview(sandbox, 1, &[]).points.into_iter();
    points.map(|point| point.mark).collect()
}

#[test]
fn a_check_that_passes_does_not_settle_the_failure_of_another() {
    let gate = |only: &str| format!("'{ORK}' gate -- {CHECK} {only}");
    let sandbox = working(&format!("{}\n{}", gate("tickets"), gate("'a  few' lib")));
    check(&sandbox, "[ \"$1\" != tickets ]");
    assert_answered(&sandbox.ork(&HAND));
    assert_eq!(marks(&sandbox), [Mark::Failed, Mark::Passed]);

    // Nor does the same one in another directory.
    let gate = format!("'{ORK}' gate -- {CHECK}");
    let sandbox = working(&format!("{gate}\ncd other\n{gate}\ncd ..\n{gate}"));
    check(&sandbox, "[ -e tried ] || ! echo > tried");
    fs::create_dir(sandbox.path("other")).unwrap();
    fs::write(sandbox.path("other/check.sh"), "exit 3").unwrap();
    assert_answered(&sandbox.ork(&HAND));
    assert_eq!(marks(&sandbox), [Mark::Failed, Mark::Passed]);
}

#[test]
fn an_argument_can_be_a_secret_so_no_event_has_one() {
    let sandbox = working(&format!(
        "'{ORK}' gate -- /usr/bin/env KEY=hunter2 {CHECK} --token=hunter2 hunter2"
    ));
    check(&sandbox, "");
    assert_answered(&sandbox.ork(&HAND));
    assert_eq!(marks(&sandbox), [Mark::Passed]);
    let text = fs::read_to_string(sandbox.ork_home().join("runs/1/events.jsonl")).unwrap();
    assert!(!text.contains("hunter2"), "{text}");
}

#[test]
fn a_run_can_end_before_its_check() {
    let gate = format!("'{ORK}' gate -- {CHECK}");
    let sandbox = working(&format!(
        "{gate} > /dev/null 2>&1 &\nuntil [ -e started ]; do /bin/sleep 0.01; done"
    ));
    check(
        &sandbox,
        "echo > started; until [ -e release ]; do /bin/sleep 0.01; done",
    );
    let run = sandbox.ork(&HAND);
    fs::write(sandbox.path("release"), "").unwrap();
    assert_eq!(run.stdout, "ANSWER\n", "{}", run.stderr);
    let seen = overview(&sandbox, 1, &[]);
    assert_eq!((seen.state, seen.unfinished.len()), (State::Answered, 1));
}

#[test]
fn a_command_that_is_deferred_never_ran() {
    let wait = "until [ -e paused ]; do /bin/sleep 0.01; done";
    let sandbox = working(&format!("{wait}; '{ORK}' gate -- /bin/sh check.sh"));
    check(&sandbox, "echo > started");
    let run = sandbox.prepare(&HAND).start();
    let record = sandbox.ork_home().join("runs/1/record.json");
    wait_until("the run", || record.exists());
    assert_eq!(sandbox.ork(&["gate", "--pause"]).code, Some(0));
    fs::write(sandbox.path("paused"), "").unwrap();
    assert_answered(&run.finish());
    assert_eq!(fs::read_to_string(sandbox.path("code")).unwrap(), "75\n");
    assert!(!sandbox.path("started").exists());
    assert_eq!(steps(&sandbox, 1), check_steps(&[Step::Deferred]));
    let seen = overview(&sandbox, 1, &[]);
    assert_eq!((seen.points.len(), seen.unfinished.len()), (0, 1));
}

#[test]
fn a_command_inside_another_one_adds_nothing() {
    let sandbox = checking("");
    check(&sandbox, &format!("'{ORK}' gate -- /bin/sh check-2.sh"));
    fs::write(sandbox.path("check-2.sh"), "echo > nested").unwrap();
    assert_answered(&sandbox.ork(&HAND));
    assert!(sandbox.path("nested").exists());
    assert_eq!(
        steps(&sandbox, 1),
        check_steps(&[Step::Started, Step::Passed])
    );
}

#[test]
fn a_store_that_cannot_be_written_is_no_concern_of_the_command() {
    let events = "\"$HOME/.cache/ork/runs/1/events.jsonl\"";
    let gate = format!("'{ORK}' gate -- /bin/sh check.sh");
    let sandbox = working(&format!("/bin/chmod 400 {events}; {gate}"));
    check(&sandbox, "echo > started");
    assert_answered(&sandbox.ork(&HAND));
    assert_eq!(fs::read_to_string(sandbox.path("code")).unwrap(), "0\n");
    let notes = fs::read_to_string(sandbox.path("notes")).unwrap();
    assert!(notes.starts_with("gate: the full output is in "), "{notes}");
    assert_eq!(notes.lines().count(), 1, "{notes}");
    assert_eq!(steps(&sandbox, 1), []);
}

#[test]
fn only_a_run_that_goes_on_hears_of_a_command() {
    let sandbox = checking("");
    check(&sandbox, "exit 0");
    assert_answered(&sandbox.ork(&HAND));
    let before = events(&sandbox, 1);
    // Something that a worker left behind, a CLI that is asked for its quota, and nobody's worker.
    for run in ["1", "7", "quota", ""] {
        let gate = ["gate", "--", "/bin/sh", "check.sh"];
        let gate = sandbox.prepare(&gate).env("ORK_RUN", run).run();
        assert_eq!(gate.code, Some(0), "{run}: {}", gate.stderr);
    }
    assert_eq!(events(&sandbox, 1), before);
    assert!(!sandbox.ork_home().join("runs/7").exists());
}

#[test]
fn a_gate_that_is_killed_leaves_nothing_that_counts() {
    let gate = format!("'{ORK}' gate -- /bin/sh check.sh &");
    let kill = "until [ -e started ]; do /bin/sleep 0.01; done; kill -KILL $!; wait $!";
    let sandbox = working(&format!("{gate}\n{kill}"));
    check(&sandbox, "echo > started; exec /bin/sleep 1");
    assert_answered(&sandbox.ork(&HAND));
    assert_eq!(steps(&sandbox, 1), check_steps(&[Step::Started]));
    // The gate stays shut until the command has ended as well. After that nobody claims that it
    // waits, runs or has failed, even while the run goes on.
    wait_until("the end of the command", || live(&sandbox).is_empty());
    let mut story = Story::default();
    for event in events(&sandbox, 1) {
        story.add(event);
    }
    let seen = story.overview(&Standing::GoesOn, 0, &live(&sandbox));
    assert_eq!((seen.state, seen.points), (State::Working, vec![]));
}

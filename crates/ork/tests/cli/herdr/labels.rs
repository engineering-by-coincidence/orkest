//! The labels that say how a worker stands, which the pages in its terminal keep current.

use std::fs;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::json;

use super::core::StandInCore;
use crate::support::{Running, Sandbox, wait_until};
use crate::terminal::Terminal;
use crate::worker::{WORKERS, codex, print};

const ORK: &str = env!("CARGO_BIN_EXE_ork");
const HAND: [&str; 7] = ["run", "--harness", "codex", "--model", "m-1", "Fix", "it."];
const VIEW: [&str; 4] = ["run", "follow", "1", "--view"];

/// How long the labels stay as they are after a question to Herdr.
const PAUSE: Duration = Duration::from_secs(2);

fn says(text: &str) -> String {
    let item = json!({ "type": "agent_message", "text": text });
    print(&json!({ "type": "item.completed", "item": item }).to_string())
}

fn until(file: &str) -> String {
    format!("until [ -e {file} ]; do /bin/sleep 0.05; done")
}

/// Run 1 with the pages about it, which are in terminal t1.
struct Watched {
    sandbox: Sandbox,
    core: StandInCore,
    run: Running,
    view: Terminal,
}

/// A worker that does this one after the other.
fn watched(core: impl Fn(&Sandbox) -> StandInCore, work: &[String]) -> Watched {
    let begin = print(r#"{"type":"thread.started","thread_id":"s-1"}"#);
    let end = print(WORKERS[1].2);
    let sandbox = codex(&format!("{begin}\n{}\n{end}", work.join("\n")));
    let run = sandbox.prepare(&HAND).start();
    let record = sandbox.ork_home().join("runs/1/record.json");
    wait_until("the run", || record.exists());
    let core = core(&sandbox);
    let view = core.attach(sandbox.prepare(&VIEW).env("TERM", "xterm"), "t1");
    let view = Terminal::start(view, (80, 24));
    Watched {
        sandbox,
        core,
        run,
        view,
    }
}

/// Herdr with a terminal that shows this run.
fn showing(run: &'static str) -> impl Fn(&Sandbox) -> StandInCore {
    move |sandbox| {
        let core = StandInCore::start(sandbox);
        core.add_own_terminal("t1", Path::new("/"));
        core.set_label("t1", "ork.run", run);
        core.set_label("t1", "ork.state", "working");
        core
    }
}

impl Watched {
    fn go(&self, file: &str) {
        fs::write(self.sandbox.path(file), "").expect("the file can be written");
    }

    fn state(&self) -> String {
        let mut labels = self.core.labels("t1");
        labels.remove("ork.state").unwrap_or_default()
    }

    fn update(&self) -> String {
        let mut labels = self.core.labels("t1");
        labels.remove("ork.update").unwrap_or_default()
    }

    /// Which labels each change was about.
    fn changes(&self) -> Vec<String> {
        let patches = self.core.label_patches().into_iter();
        let names = patches.map(|(_, labels)| labels.into_keys().collect::<Vec<_>>());
        names.map(|it| it.join(" ")).collect()
    }

    fn end(self) -> StandInCore {
        assert_eq!(self.run.finish().code, Some(0));
        assert_eq!(self.view.finish().0.code, Some(0));
        self.core
    }
}

#[test]
fn the_pages_say_how_the_worker_stands_and_only_when_that_changes() {
    let work = [
        says("I look."),
        until("one"),
        says("Blocked: no key for \x1b[2Jthe registry"),
        until("two"),
        says("Blocked: none"),
        until("three"),
    ];
    let watched = watched(showing("1"), &work);
    wait_until("the first words", || watched.update() == "I look.");
    let first = Instant::now();
    watched.go("one");
    wait_until("the blocker", || watched.state() == "blocked");
    // Once in two seconds, less what it took to notice the first change.
    assert!(first.elapsed() > PAUSE * 3 / 4, "{:?}", first.elapsed());
    let update = watched.update();
    assert!(update.starts_with("no key for"), "{update:?}");
    assert!(update.ends_with("the registry"), "{update:?}");
    assert!(!update.contains(char::is_control), "{update:?}");

    assert_eq!(watched.changes(), ["ork.update", "ork.state ork.update"]);

    watched.core.clear_calls();
    sleep(PAUSE + PAUSE / 2);
    assert_eq!(watched.core.calls(), [], "nothing has changed");
    watched.go("two");
    wait_until("the end of it", || watched.state() == "working");
    assert_eq!(watched.changes(), ["ork.state ork.update"]);
    watched.go("three");
    watched.end();
}

#[test]
fn a_check_that_waits_in_the_gate_calls_nobody() {
    let check = format!("'{ORK}' gate --exclusive -- /bin/sh check-2.sh");
    let old = |sandbox: &Sandbox| {
        let core = showing("1")(sandbox);
        core.set_label("t1", "ork.update", "old");
        core
    };
    let watched = watched(old, &[until("one"), check, until("two")]);
    wait_until("the first look", || watched.update().is_empty());
    let hold = format!("echo > held; {}", until("free"));
    fs::write(watched.sandbox.path("check.sh"), hold).expect("the script can be written");
    let hold = ["gate", "--exclusive", "--", "/bin/sh", "check.sh"];
    let other = watched.sandbox.prepare(&hold).start();
    wait_until("another command", || watched.sandbox.path("held").exists());
    watched.go("check-2.sh");
    watched.go("one");
    wait_until("the wait", || watched.state() == "waiting");
    let reason = watched.update();
    assert!(reason.contains("runs first"), "{reason:?}");
    watched.go("free");
    assert_eq!(other.finish().code, Some(0));
    let has_passed = || watched.update().ends_with("check-2.sh passed");
    wait_until("the check", has_passed);
    assert_eq!(watched.state(), "working");
    watched.go("two");
    watched.end();
}

#[test]
fn a_herdr_that_does_not_answer_holds_nothing_up() {
    let watched = watched(StandInCore::silent, &[until("one")]);
    wait_until("the question", || watched.core.held() > 0);
    watched.view.press("2");
    watched.view.wait_for("[2 Activity]");
    watched.view.press("1");
    watched.view.wait_for("[1 Overview]");
    sleep(2 * PAUSE);
    assert_eq!(watched.core.held(), 1, "it is left alone for longer");
    watched.go("one");
    watched.end();
}

#[test]
fn a_terminal_of_another_run_keeps_its_labels() {
    let watched = watched(
        showing("2"),
        &[until("one"), says("I go on."), until("two")],
    );
    wait_until("the question", || !watched.core.calls().is_empty());
    watched.go("one");
    sleep(PAUSE + PAUSE / 2);
    watched.go("two");
    let core = watched.end();
    assert_eq!(core.label_patches(), []);
    assert_eq!(core.calls().len(), 1, "it is asked only once");
}

//! ork run follow --view: pages about a run in a terminal.

use std::ffi::OsStr;
use std::fs;
use std::thread::sleep;
use std::time::Duration;

use serde_json::Value;

use super::HAND;
use crate::support::{Running, Sandbox, wait_until};
use crate::terminal::Terminal;
use crate::worker::{WORKERS, answering, busy, codex, print, wait_for_words};

const VIEW: [&str; 4] = ["run", "follow", "1", "--view"];
const SIZE: (u16, u16) = (80, 24);

/// Opens the pages about run 1.
fn open(sandbox: &Sandbox) -> Terminal {
    Terminal::start(sandbox.prepare(&VIEW).env("TERM", "xterm"), SIZE)
}

/// A worker that works until it is stopped.
fn working() -> (Sandbox, Running) {
    let sandbox = busy();
    let run = sandbox.prepare(&HAND).start();
    wait_for_words(&sandbox);
    (sandbox, run)
}

fn stop(sandbox: &Sandbox, run: Running) {
    drop(run);
    wait_until("the end of the worker", || sandbox.path("stopped").exists());
}

fn goes_on(sandbox: &Sandbox) -> bool {
    sandbox.ork(&["status"]).stdout.contains("run 1 ")
}

/// Makes a run look as if it began an hour earlier.
fn age(sandbox: &Sandbox) {
    let path = sandbox.ork_home().join("runs/1/record.json");
    let text = fs::read_to_string(&path).expect("the run has a record");
    let mut record: Value = serde_json::from_str(&text).expect("the record is JSON");
    let started = record.get_mut("started").expect("it says when it began");
    *started = started.as_u64().map(|it| it - 3600).into();
    fs::write(path, record.to_string()).expect("the record can be written");
}

#[test]
fn it_opens_on_the_overview_and_keys_lead_to_the_other_pages() {
    let (sandbox, run) = working();
    let terminal = open(&sandbox);
    let screen = terminal.wait_for("[1 Overview]");
    assert!(terminal.is_taken());
    assert!(screen.contains("Fix it."), "{screen}");
    assert!(screen.contains("WORKING"), "{screen}");

    terminal.press("2");
    terminal.wait_for("[2 Activity]");
    terminal.press("\t");
    let screen = terminal.wait_for("[3 Raw output]");
    assert!(screen.contains("0:00 I look."), "{screen}");
    // A slow connection delivers a key in pieces.
    for piece in ["\x1b", "[", "D"] {
        terminal.press(piece);
        sleep(Duration::from_millis(150));
    }
    terminal.wait_for("[2 Activity]");

    terminal.press("q");
    let (end, _) = terminal.finish();
    let note = "run 1 goes on\nto watch it again: ork run follow 1 --view\n";
    assert_eq!((end.code, end.stderr.as_str()), (Some(0), note));
    assert!(goes_on(&sandbox));
    stop(&sandbox, run);
}

#[test]
fn it_ends_with_the_run_and_with_the_same_words_and_code() {
    let answer = WORKERS[1].2;
    let failure = r#"{"type":"thread.started","thread_id":"s-1"}
{"type":"turn.failed","error":{"message":"No."}}"#;
    for (output, code, start) in [
        (answer, 0, "run 1 ended after "),
        (failure, 1, "error: run 1 failed after "),
    ] {
        let start_of_work = answer.lines().next().unwrap();
        let said = r#"{"type":"item.completed","item":{"type":"agent_message","text":"I look."}}"#;
        let go = "until [ -e go ]; do /bin/sleep 0.05; done";
        let work = [
            print(start_of_work),
            print(said),
            go.to_owned(),
            print(output),
        ];
        let sandbox = codex(&work.join("\n"));
        let run = sandbox.prepare(&HAND).start();
        wait_for_words(&sandbox);
        let terminal = open(&sandbox);
        terminal.wait_for("[1 Overview]");
        fs::write(sandbox.path("go"), "").unwrap();
        let (end, _) = terminal.finish();
        assert_eq!(run.finish().code, Some(code));
        assert_eq!(end.code, Some(code), "{}", end.stderr);
        assert!(end.stderr.starts_with(start), "{}", end.stderr);
        let plain = sandbox.ork(&["run", "follow", "1"]);
        assert_eq!((end.code, end.stderr), (plain.code, plain.stderr));
    }
}

#[test]
fn a_pasted_text_presses_no_keys() {
    let (sandbox, run) = working();
    let terminal = open(&sandbox);
    terminal.wait_for("[1 Overview]");
    assert!(terminal.written().contains("\x1b[?2004h"));
    terminal.press("\x1b[200~quit 3\nrm -r build\n\x1b[201~");
    terminal.press("2");
    terminal.wait_for("[2 Activity]");
    terminal.press("q");
    assert_eq!(terminal.finish().0.code, Some(0));
    stop(&sandbox, run);
}

#[test]
fn ctrl_c_stops_the_looking_and_not_the_run() {
    let (sandbox, run) = working();
    let terminal = open(&sandbox);
    terminal.wait_for("[1 Overview]");
    terminal.press("\x03");
    let (end, _) = terminal.finish();
    // A signal has ended it, as without the pages.
    assert_eq!((end.code, end.stderr.as_str()), (None, ""));
    assert!(goes_on(&sandbox));
    stop(&sandbox, run);
}

#[test]
fn the_screen_comes_back_when_the_pages_are_killed() {
    let (sandbox, run) = working();
    let terminal = open(&sandbox);
    terminal.wait_for("[1 Overview]");
    assert!(terminal.has_pages());
    let id = terminal.id().to_string();
    sandbox.program("/bin/kill", &["-KILL", &id]).run();
    wait_until("the usual screen", || !terminal.has_pages());
    assert!(terminal.written().ends_with("\x1b[?25h\x1b[?1049l"));
    stop(&sandbox, run);
}

#[test]
fn another_size_is_another_screen() {
    let (sandbox, run) = working();
    let terminal = open(&sandbox);
    terminal.wait_for("[1 Overview]");
    assert!(terminal.screen()[23].contains("[1 Overview]"));
    terminal.resize((24, 8));
    wait_until("the smaller screen", || {
        terminal.screen()[7] == "[1 Overview] 2 3 q close"
    });
    assert!(terminal.screen()[8..].iter().all(String::is_empty));
    terminal.press("q");
    assert_eq!(terminal.finish().0.code, Some(0));
    stop(&sandbox, run);
}

#[test]
fn a_run_that_was_over_before_stays_until_someone_closes_it() {
    let work = r#"{"type":"turn.failed","error":{"message":"No."}}"#;
    let sandbox = codex(&print(work));
    assert_eq!(sandbox.ork(&HAND).code, Some(1));
    age(&sandbox);
    for (no_color, has_colours) in [("", true), ("1", false)] {
        let program = sandbox.prepare(&VIEW).env("TERM", "xterm");
        let terminal = Terminal::start(program.env("NO_COLOR", no_color), SIZE);
        let screen = terminal.wait_for("FAILED");
        assert!(screen.contains("No."), "{screen}");
        // Nothing changes any more, so nothing is drawn.
        terminal.wait_for("[1 Overview]");
        let written = terminal.written();
        sleep(Duration::from_millis(500));
        assert_eq!(terminal.written(), written);
        assert_eq!(written.contains("\x1b[1;31m"), has_colours, "{written:?}");
        terminal.press("q");
        let (end, _) = terminal.finish();
        assert_eq!(end.code, Some(1));
        assert!(end.stderr.starts_with("error: run 1 failed after "));
    }
}

#[test]
fn without_a_terminal_that_can_show_pages_nothing_is_different() {
    let sandbox = answering();
    assert_eq!(sandbox.ork(&HAND).code, Some(0));
    age(&sandbox);
    let json = [&VIEW[..], &["--json"]].concat();
    for (view, plain) in [
        (&VIEW[..], &VIEW[..3]),
        (&json, &["run", "follow", "1", "--json"]),
    ] {
        let term = [("TERM", OsStr::new("xterm"))];
        let [view, plain] = [view, plain].map(|arguments| sandbox.ork_with(arguments, &term));
        assert_eq!(
            (view.code, view.stdout, view.stderr),
            (plain.code, plain.stdout, plain.stderr)
        );
    }
    let in_terminal = |arguments: &[&str], term: Option<&str>| {
        let program = sandbox.prepare(arguments);
        let program = match term {
            Some(term) => program.env("TERM", term),
            None => program,
        };
        let (end, written) = Terminal::start(program, SIZE).finish();
        (end.code, end.stderr, written)
    };
    let plain = in_terminal(&VIEW[..3], Some("xterm"));
    assert!(plain.2.contains("0:00 ANSWER"), "{}", plain.2);
    assert_eq!(in_terminal(&VIEW, Some("dumb")), plain);
    assert_eq!(in_terminal(&VIEW, None), plain);
    let plain = in_terminal(&["run", "follow", "1", "--json"], Some("xterm"));
    assert_eq!(in_terminal(&json, Some("xterm")), plain);
}

#[test]
fn a_run_that_ended_before_its_pages_could_open_leaves_no_terminal_behind() {
    let sandbox = answering();
    assert_eq!(sandbox.ork(&HAND).code, Some(0));
    let (end, written) = open(&sandbox).finish();
    assert_eq!(end.code, Some(0));
    assert!(written.contains("0:00 ANSWER"), "{written}");
}

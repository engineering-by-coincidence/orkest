//! Whole screens, as someone sees them.

mod pages;

use ork_delegation::{Job, Mark, Note, Overview, Point, Row, State, Step, What};

use super::overview::{self, Facts};
use super::text::{Line, Tone};
use super::{Page, frame};

/// When the run began. It is looked at 64 minutes later.
const START: u64 = 1_000_000;
const NOW: u64 = START + 3840;

fn note(at: u64, text: &str) -> Note {
    Note {
        at: START + at,
        text: text.to_owned(),
    }
}

fn point(at: u64, mark: Mark, text: &str) -> Point {
    Point {
        at: START + at,
        mark,
        text: text.to_owned(),
    }
}

fn row(from: u64, what: What) -> Row {
    Row {
        from: START + from,
        to: START + from,
        count: 1,
        what,
    }
}

fn job(command: &str, step: Step) -> What {
    What::Job(Job {
        pid: 7,
        command: command.to_owned(),
        step,
    })
}

/// A run of which nothing is known but that it goes on.
fn quiet() -> Overview {
    Overview {
        state: State::Working,
        since: START,
        latest: None,
        blocker: None,
        next: None,
        trouble: None,
        points: Vec::new(),
        earlier: 0,
    }
}

/// The run of the picture that the pages were made after.
fn clouds() -> (Overview, Vec<Row>) {
    let overview = Overview {
        state: State::Queued {
            command: "gradle test".to_owned(),
            reason: "cargo test in website runs first (CPU busy)".to_owned(),
        },
        since: NOW - 1140,
        latest: Some(note(
            3000,
            "The agent corrected cloud spacing and improved the appearance of sparse clouds.",
        )),
        next: Some(note(3000, "Publish after the tests pass.")),
        points: vec![
            point(900, Mark::Reported, "Identified three visual regressions"),
            point(1500, Mark::Passed, "cargo test"),
            point(2000, Mark::Failed, "gradle test"),
        ],
        ..quiet()
    };
    let mut checks = row(2100, What::Did("command_execution gh pr checks".to_owned()));
    (checks.to, checks.count) = (START + 2700, 15);
    let rows = vec![
        row(60, What::Said("I look at the shader.".to_owned())),
        checks,
        row(2728, What::Said("Updated regression coverage".to_owned())),
        row(3000, What::Failed("exit code 1".to_owned())),
        row(3014, job("gradle test", Step::Queued)),
    ];
    (overview, rows)
}

fn page(overview: &Overview, rows: &[Row], size: (usize, usize)) -> Vec<Line> {
    let facts = Facts {
        overview,
        rows,
        started: START,
        now: NOW,
    };
    let lines = overview::lines(facts, size.0);
    let task = frame::task((Tone::Strong, "◉"), "Refine night clouds", "1h 04m", size.0);
    frame::screen(task, Page::Overview, &lines, 0, size)
}

/// The bare letters of a screen. No line may be wider than the screen.
fn show(screen: &[Line], (width, height): (usize, usize)) -> String {
    assert_eq!(screen.len(), height);
    let lines = screen.iter().map(|line| {
        assert!(line.width() <= width, "{:?} is too wide", line.text());
        line.text().trim_end().to_owned() + "\n"
    });
    // A literal begins on a line of its own.
    format!("\n{}", lines.collect::<String>())
}

fn overview(overview: &Overview, rows: &[Row], size: (usize, usize)) -> String {
    show(&page(overview, rows, size), size)
}

#[test]
fn a_run_that_waits_says_what_for() {
    let (about, rows) = clouds();
    let expected = r"
 ◉  Refine night clouds                                  1h 04m

 WAITING FOR VERIFICATION                                   19m
 Not verified yet. gradle test waits: cargo test in website
 runs first (CPU busy)

 The agent corrected cloud spacing and improved the appearance
 of sparse clouds.
 said 14m ago

 •  Identified three visual regressions                reported
 ✓  cargo test                                           passed
 ✗  gradle test                                          failed
 →  Next: Publish after the tests pass.                reported

 ── Recent activity ───────────────────────────────────────────

 35:00   - command_execution gh pr checks  15 times, last 45:00
 45:28   • Updated regression coverage
 50:00   ! exit code 1
 50:14   ○ gradle test waits

 14 repeated checks folded


 [1 Overview]  2 Activity   3 Raw output    ↑↓ scroll   q close
";
    assert_eq!(overview(&about, &rows, (64, 26)), expected);
}

#[test]
fn forty_columns_are_enough() {
    let (about, rows) = clouds();
    let expected = r"
 ◉  Refine night clouds          1h 04m

 WAITING FOR VERIFICATION           19m
 Not verified yet. gradle test waits:
 cargo test in website runs first (CPU
 busy)

 The agent corrected cloud spacing and
 improved the appearance of sparse
 clouds.
 said 14m ago

 • Identified three visual regressions
                               reported
 ✓ cargo test                    passed
 ✗ gradle test                   failed
 → Next: Publish after the tests pass.
                               reported

 ── Recent activity ───────────────────

 35:00 - command_execution gh pr c… 15×
 45:28 • Updated regression coverage
 50:00 ! exit code 1
 50:14 ○ gradle test waits

 ↓ 1 more line
 [1 Overview] 2 Activity 3 Raw output q
";
    assert_eq!(overview(&about, &rows, (40, 28)), expected);
}

#[test]
fn twenty_four_columns_and_eight_lines_show_the_state_first() {
    let (about, rows) = clouds();
    let expected = r"
◉ Refine night…   1h 04m
WAITING FOR VERIFICATION
                     19m
Not verified yet. gradle
test waits: cargo test
in website runs first…
↓ 25 more lines
[1 Overview] 2 3 q close
";
    assert_eq!(overview(&about, &rows, (24, 8)), expected);
}

#[test]
fn twenty_four_columns_hold_everything() {
    let (about, rows) = clouds();
    let expected = r"
◉ Refine night…   1h 04m

WAITING FOR VERIFICATION
                     19m
Not verified yet. gradle
test waits: cargo test
in website runs first…

The agent corrected
cloud spacing and
improved the appearance
of sparse clouds.
said 14m ago

• Identified three
  visual regressions
                reported
✓ cargo test      passed
✗ gradle test     failed
→ Next: Publish after
  the tests pass.
                reported

── Recent activity ─────

35:00 - command_exe… 15×
45:28 • Updated regress…
50:00 ! exit code 1
50:14 ○ gradle te… waits

14 repeated checks
folded


[1 Overview] 2 3 q close
";
    assert_eq!(overview(&about, &rows, (24, 35)), expected);
}

#[test]
fn a_worker_that_says_nothing_is_not_judged() {
    let (_, rows) = clouds();
    let expected = r"
 ◉  Refine night clouds                              1h 04m

 WORKING

 No update yet. Last action 19m ago: command_execution gh
 pr checks

 ── Recent activity ───────────────────────────────────────

 35:00   - command_execution gh pr c…  15 times, last 45:00

 ↓ 1 more line
 [1 Overview]  2 Activity   3 Raw output            q close
";
    assert_eq!(
        overview(&quiet(), rows.get(1..2).unwrap_or_default(), (60, 13)),
        expected
    );
}

#[test]
fn nothing_is_known_at_the_start() {
    let expected = r"
 ◉  Refine night clouds                              1h 04m
 WORKING

 No update yet.



 [1 Overview]  2 Activity   3 Raw output            q close
";
    assert_eq!(overview(&quiet(), &[], (60, 8)), expected);
}

#[test]
fn a_blocker_is_the_word_of_the_worker() {
    let about = Overview {
        state: State::Checking {
            command: "cargo test".to_owned(),
        },
        since: NOW - 40,
        blocker: Some(note(
            3000,
            "No access to the staging database, so the migration cannot be tried.",
        )),
        trouble: Some(note(3100, "psql: could not connect to server")),
        ..quiet()
    };
    let expected = r"
 ◉  Refine night clouds                              1h 04m

 VERIFYING                                              40s
 Says it is blocked
 cargo test runs

 No update yet.

 !  psql: could not connect to server   tool failed 12m ago
 ⚠  Blocked: No access to the staging          said 14m ago
    database, so the migration cannot be
    tried.

 [1 Overview]  2 Activity   3 Raw output            q close
";
    assert_eq!(overview(&about, &[], (60, 14)), expected);
}

#[test]
fn a_failed_check_stays_after_the_end() {
    let about = Overview {
        state: State::Answered,
        since: NOW - 300,
        latest: Some(note(3540, "Done.\n\nThe shader test still fails.")),
        points: clouds().0.points,
        earlier: 3,
        ..quiet()
    };
    let expected = r"
 ◉  Refine night clouds                              1h 04m

 FINISHED                                            5m ago
 Not verified. gradle test failed 30m ago

 Done.
 The shader test still fails.
 said 5m ago

    3 earlier ones
 •  Identified three visual regressions            reported
 ✓  cargo test                                       passed
 ✗  gradle test                                      failed


 [1 Overview]  2 Activity   3 Raw output            q close
";
    assert_eq!(overview(&about, &[], (60, 16)), expected);
}

#[test]
fn an_older_failure_stays_in_sight_when_a_wider_check_has_passed_since() {
    let about = Overview {
        points: vec![
            point(1500, Mark::Failed, "cargo test --test tickets"),
            point(2000, Mark::Passed, "cargo test"),
            point(2100, Mark::Reported, "Fixed the parser"),
        ],
        ..quiet()
    };
    let expected = r"
 ◉  Refine night clouds                              1h 04m

 WORKING

 No update yet.

 ✗  cargo test --test tickets                        failed
 ✓  cargo test                                       passed
 •  Fixed the parser                               reported


 [1 Overview]  2 Activity   3 Raw output            q close
";
    assert_eq!(overview(&about, &[], (60, 12)), expected);
}

#[test]
fn a_run_that_failed_says_why() {
    let about = Overview {
        state: State::Failed("its time was up".to_owned()),
        since: NOW - 10,
        ..quiet()
    };
    let expected = r"
 ◉  Refine night clouds                              1h 04m
 FAILED                                            just now
 its time was up

 No update.



 [1 Overview]  2 Activity   3 Raw output            q close
";
    assert_eq!(overview(&about, &[], (60, 9)), expected);
}

#[test]
fn wide_letters_and_sequences_keep_every_line_in_place() {
    let about = Overview {
        latest: Some(note(
            3790,
            "雲の間隔を直しました。\x1b[2J 🚀 e\u{301}\u{9b}31m\x07 done\tnow",
        )),
        points: vec![point(
            9,
            Mark::Reported,
            "まばらな雲の見え方を\x1b]0;x\x07良くした",
        )],
        ..quiet()
    };
    let rows = [row(
        5,
        What::Did("Read\r 雲の形と色をもう一度よく見て直す.txt".to_owned()),
    )];
    let expected = r"
 ◉  Refine night clouds    1h 04m

 WORKING

 雲の間隔を直しました。[2J 🚀
 é31m done  now
 said just now

 • まばらな雲の見え方を]0;x良くし
   た                    reported

 ── Recent activity ─────────────

  0:05 - Read 雲の形と色をもう一…



 [1 Overview] 2 3         q close
";
    let screen = overview(&about, &rows, (34, 18));
    assert_eq!(screen.replace("e\u{301}", "é"), expected);
}

#[test]
fn what_needs_someone_stands_out_and_what_is_only_said_does_not() {
    let (about, rows) = clouds();
    let about = Overview {
        blocker: Some(note(3000, "No access.")),
        ..about
    };
    let screen = page(&about, &rows, (90, 40));
    let tone = |words| screen.iter().find_map(|line| line.tone_of(words));
    for (words, expected) in [
        ("WAITING FOR", Tone::Warning),
        ("Says it is blocked", Tone::Warning),
        ("Not verified yet", Tone::Warning),
        ("Blocked: No access", Tone::Warning),
        ("The agent corrected", Tone::Plain),
        ("Identified three", Tone::Plain),
        ("cargo test", Tone::Warning),
        ("✓", Tone::Good),
        ("✗", Tone::Bad),
        ("gh pr checks", Tone::Dim),
        ("exit code 1", Tone::Bad),
    ] {
        assert_eq!(tone(words), Some(expected), "{words}");
    }
}

#[test]
fn no_size_is_too_small_or_too_large() {
    let (about, rows) = clouds();
    for width in (0..60).chain([200, 1000]) {
        for height in [0, 1, 2, 3, 4, 8, 11, 12, 100] {
            // This checks the width of every line as well.
            overview(&about, &rows, (width, height));
        }
    }
}

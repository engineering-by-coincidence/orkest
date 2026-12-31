//! What the first page says about each way that a run can stand.

use ork_delegation::{Mark, Overview, State, Step, What};

use super::{NOW, clouds, job, note, overview, point, quiet, row};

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
fn a_thought_shows_where_a_worker_is_that_says_little() {
    let thought = "Both tests fail before my change. I correct the offset of the page first.";
    let mut about = Overview {
        thought: Some(note(3540, thought)),
        ..quiet()
    };
    let expected = r"
 ◉  Refine night clouds                              1h 04m

 WORKING

 Both tests fail before my change. I correct the offset of
 the page first.
 thought 5m ago




 [1 Overview]  2 Activity   3 Raw output            q close
";
    assert_eq!(overview(&about, &[], (60, 12)), expected);

    about.latest = Some(note(3000, "I run the tests."));
    let expected = r"
 ◉  Refine night clouds                              1h 04m

 WORKING

 I run the tests.
 said 14m ago
 Both tests fail before my change. I correct the offset of
 the page first.
 thought 5m ago


 [1 Overview]  2 Activity   3 Raw output            q close
";
    assert_eq!(overview(&about, &[], (60, 12)), expected);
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

 !  psql: could not connect to server   tool failed 12m ago
 ⚠  Blocked: No access to the staging          said 14m ago
    database, so the migration cannot be
    tried.

 [1 Overview]  2 Activity   3 Raw output            q close
";
    assert_eq!(overview(&about, &[], (60, 12)), expected);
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
fn a_run_that_ended_before_its_checks_is_not_verified() {
    let about = Overview {
        state: State::Answered,
        since: NOW - 300,
        latest: Some(note(3540, "All changes are in.")),
        unfinished: vec!["cargo test".to_owned(), "tsc".to_owned()],
        ..quiet()
    };
    let expected = r"
 ◉  Refine night clouds                              1h 04m

 FINISHED                                            5m ago
 Not verified. The gate saw no result of cargo test, tsc

 All changes are in.
 said 5m ago




 [1 Overview]  2 Activity   3 Raw output            q close
";
    assert_eq!(overview(&about, &[], (60, 12)), expected);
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
fn a_worker_that_has_gone_quiet_does_not_look_busy() {
    let rows = [row(1500, What::Did("Bash npm run bench-index".to_owned()))];
    let mut about = Overview {
        latest: Some(note(1490, "I measure the index.")),
        ..quiet()
    };
    let expected = r"
 ◉  Refine night clouds                              1h 04m

 WORKING

 I measure the index.
 said 39m ago
 Nothing new for 39m. Last action: Bash npm run bench-index

 ── Recent activity ───────────────────────────────────────

 25:00   - Bash npm run bench-index


 [1 Overview]  2 Activity   3 Raw output            q close
";
    assert_eq!(overview(&about, &rows, (60, 14)), expected);

    // One more of an earlier row is news as well.
    let mut looks = row(1000, What::Did("Bash ps aux".to_owned()));
    looks.to = NOW - 10;
    let screen = overview(&about, &[looks, rows[0].clone()], (60, 20));
    assert!(!screen.contains("Nothing new"), "{screen}");

    // It is known what these wait for, and one that has just thought is there.
    let waits = State::Checking {
        command: "npm test".to_owned(),
    };
    let states = [
        (waits, None),
        (State::Answered, None),
        (State::Working, Some(note(3700, "Hm."))),
    ];
    for (state, thought) in states {
        (about.state, about.thought) = (state, thought);
        let screen = overview(&about, &rows, (60, 20));
        assert!(!screen.contains("Nothing new"), "{screen}");
    }
}

#[test]
fn a_report_at_the_end_has_more_room() {
    let report: Vec<_> = (1..20).map(|line| format!("Point {line}.")).collect();
    let mut about = Overview {
        latest: Some(note(3800, &report.join("\n"))),
        ..quiet()
    };
    for (state, last) in [(State::Working, 6), (State::Answered, 12)] {
        about.state = state;
        let screen = overview(&about, &[], (60, 40));
        assert!(screen.contains(&format!("Point {last}")), "{screen}");
        assert!(!screen.contains(&format!("Point {}", last + 1)), "{screen}");
        assert!(screen.contains("more under Activity"), "{screen}");
    }
}

#[test]
fn a_command_that_has_come_further_is_there_once() {
    let mut other = job("npm run lint", Step::Started);
    if let What::Job(job) = &mut other {
        job.pid = 8;
    }
    let rows = [
        row(60, What::Said("I test it.".to_owned())),
        row(70, job("npm test", Step::Queued)),
        row(80, job("npm test", Step::Started)),
        row(85, other),
        row(90, job("npm test", Step::Passed)),
    ];
    let screen = overview(&quiet(), &rows, (60, 20));
    for shown in ["I test it.", "npm test passed", "npm run lint runs"] {
        assert!(screen.contains(shown), "{screen}");
    }
    for outdated in ["npm test waits", "npm test runs"] {
        assert!(!screen.contains(outdated), "{screen}");
    }
}

#[test]
fn a_message_of_markers_is_not_told_twice() {
    let about = Overview {
        latest: Some(note(3800, "Done: the parser\nNext: the printer")),
        points: vec![
            point(3000, Mark::Reported, "the lexer"),
            point(3800, Mark::Reported, "the parser"),
        ],
        next: Some(note(3800, "the printer")),
        ..quiet()
    };
    let expected = r"
 ◉  Refine night clouds                              1h 04m

 WORKING

 Done: the parser
 Next: the printer
 said just now

 •  the lexer                                      reported


 [1 Overview]  2 Activity   3 Raw output            q close
";
    assert_eq!(overview(&about, &[], (60, 12)), expected);
}

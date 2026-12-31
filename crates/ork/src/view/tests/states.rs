//! What the first page says about each way that a run can stand.

use ork_delegation::{Mark, Overview, State};

use super::{NOW, clouds, note, overview, point, quiet};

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

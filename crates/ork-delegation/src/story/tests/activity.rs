//! The lines of the activity.

use super::{STARTED, did, failed, job, said, story};
use crate::story::MOST_ROWS;
use crate::{Event, Row, Step, Story, What};

fn counts(story: &Story) -> Vec<usize> {
    story.rows().iter().map(|row| row.count).collect()
}

fn thought() -> What {
    What::Thought("Hm.".to_owned())
}

#[test]
fn calls_that_say_the_same_share_a_line_with_their_time() {
    let story = story([
        did("Read a.txt"),
        thought(),
        did("Read a.txt"),
        did("Read a.txt"),
        did("Read b.txt"),
    ]);
    let row = |from, to, count, call| Row {
        from: STARTED + from,
        to: STARTED + to,
        count,
        what: did(call),
    };
    let expected = [row(1, 4, 3, "Read a.txt"), row(5, 5, 1, "Read b.txt")];
    assert_eq!(story.rows(), expected);
}

#[test]
fn nothing_is_folded_across_words_failures_and_jobs() {
    let poll = || did("Bash git status");
    for between in [
        said("Hm."),
        failed("denied"),
        What::Told("Use tabs.".to_owned()),
        job(7, "cargo test", Step::Queued),
    ] {
        let story = story([poll(), poll(), between.clone(), between.clone(), poll()]);
        assert_eq!(counts(&story), [2, 1, 1, 1]);
        assert_eq!(story.rows()[1].what, between);
    }
}

#[test]
fn routine_looks_of_every_harness_share_a_line() {
    let looks = [
        // Claude Code
        "Bash git status --short Show working tree status",
        "Bash cd /repo && git status && git diff --stat main 2>&1 | tail -5 Show changes",
        "Bash sleep 60; gh run view 123 --json status --jq .status Check CI",
        "BashOutput bash_1",
        "TaskOutput b12",
        "Read /private/tmp/claude-501/x/tasks/b12.output",
        "Bash tail -20 /private/tmp/claude-501/x/tasks/b12.output",
        // Codex
        "command_execution /bin/zsh -lc 'git diff --stat HEAD~1'",
        "command_execution bash -lc \"gh pr checks 101\"",
        // Antigravity
        "run_command gh run watch 123 --exit-status /repo Watching the run",
        "command_status 5f1c",
        // OpenCode
        "bash ork status Shows the other agents",
        // Kiro
        "Check git status git status --short",
        "Wait for the checks of #101 sleep 30 && gh pr checks 101 /repo",
    ];
    assert_eq!(counts(&story(looks.map(did))), [looks.len()]);
    // The pause between two looks is not what someone wants to read.
    let polls = ["Bash gh pr checks 101", "Bash sleep 30 Wait"].map(did);
    let story = story(polls);
    assert_eq!(
        (counts(&story), &story.rows()[0].what),
        (vec![2], &did("Bash gh pr checks 101"))
    );
}

#[test]
fn a_worker_that_goes_through_the_same_looks_again_adds_no_lines() {
    let polls = [
        "Bash sleep 30 && tail -3 /tmp/build.log",
        "Bash cat /tmp/build.log | tail -5",
        "Bash curl -s http://localhost:8080/health",
        "Bash ps aux | grep cargo",
    ];
    let rounds = (0..60).map(|round| did(polls[round % polls.len()]));
    let story = story(rounds);
    assert_eq!(counts(&story), [15; 4]);
    assert_eq!(story.rows()[0].to, STARTED + 57);
}

#[test]
fn the_same_call_after_real_work_has_its_own_line() {
    let look = || did("Bash cat build.log");
    for work in [
        "Bash cargo test",
        "Edit /repo/a.rs",
        "Bash cat a > b",
        "Bash curl -X POST http://localhost/start",
        "Bash curl -d x http://localhost/start",
        "Bash curl --data x http://localhost/start",
        "Bash curl -so out.txt http://localhost/",
        "Bash ps aux | xargs kill",
        "Bash cat a.txt; rm a.txt",
    ] {
        let story = story([look(), did(work), look()]);
        assert_eq!(counts(&story), [1, 1, 1], "{work}");
    }
    // A test that is run again after an edit is news as well.
    let test = || did("Bash cargo test");
    assert_eq!(counts(&story([test(), look(), test()])), [1, 1, 1]);
}

#[test]
fn whatever_can_be_more_than_a_look_has_its_own_line() {
    let calls = [
        "Bash git status && git commit -m x",
        // The second command was on a new line.
        "Bash git status --short git add -A",
        "Bash git diff --stat HEAD git commit -am x Commit it",
        "Bash sleep 30 make",
        "Bash cd /repo make && git status",
        "Bash git status > status.txt",
        "Bash git diff --stat $(cat base)",
        "Bash git status; rm -r build",
        "Bash git stash",
        "Bash git diff",
        "Bash git statuses",
        "Bash echo done",
        "Bash gh pr merge 101",
        "Bash gh pr checks 101 && cd /a/long/path...",
        "Edit /repo/a.md Run git status",
        "Grep git status",
        "Write /repo/a.md git status",
        "Read /repo/a.output",
        "command_execution /bin/zsh -lc 'sleep 1 && ./publish.sh'",
        "Publish it npm publish && git status",
    ];
    for call in calls {
        let look = || did("Bash git status");
        let story = story([look(), did(call), look()]);
        let own = |row: &Row| row.count == 1 && row.what == did(call);
        assert!(story.rows().iter().any(own), "{call}");
    }
}

#[test]
fn a_very_long_activity_loses_its_oldest_calls_first() {
    let mut story = story([did("Read first"), said("I look."), failed("denied")]);
    for (at, step) in (STARTED + 9..).zip(0..2 * MOST_ROWS) {
        let what = did(&format!("Read {step}"));
        story.add(Event { at, what });
        assert!(story.rows().len() <= MOST_ROWS);
    }
    let rows = story.rows();
    assert_eq!(
        (&rows[0].what, &rows[1].what),
        (&said("I look."), &failed("denied"))
    );
    let last = format!("Read {}", 2 * MOST_ROWS - 1);
    assert_eq!(rows.last().unwrap().what, did(&last));
}

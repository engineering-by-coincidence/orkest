//! The first thing that someone sees of a run.

use super::{STARTED, did, failed, job, job_of, overview, points, runs, said, story, text, waits};
use crate::{Event, Live, Mark, Note, Standing, State, Step, Story, What};

fn at(story: &mut Story, minute: u64, what: What) {
    let at = STARTED + minute * 60;
    story.add(Event { at, what });
}

fn queued(command: &str, reason: &str) -> State {
    let (command, reason) = (command.to_owned(), reason.to_owned());
    State::Queued { command, reason }
}

fn checking(command: &str) -> State {
    let command = command.to_owned();
    State::Checking { command }
}

/// The example of issue 101, up to the retry that waits.
fn until_the_retry() -> Story {
    let mut story = Story::default();
    at(&mut story, 1, did("Bash ork gate -- cargo test --lib"));
    at(&mut story, 1, job(7, "cargo test", Step::Started));
    at(&mut story, 2, job(7, "cargo test", Step::Passed));
    at(&mut story, 2, said("All 18 unit tests pass."));
    at(&mut story, 3, job(8, "playwright test", Step::Started));
    at(&mut story, 5, job(8, "playwright test", Step::Failed));
    at(&mut story, 5, failed("two tickets have the number 12"));
    let blocked = "Two requests at the same time get the same ticket.\n\n\
        Blocked: integration fails on two concurrent ticket requests.";
    at(&mut story, 6, said(blocked));
    let locked = "I hold a lock while a number is taken.\n\
        Next: publish the package once the integration tests pass.";
    at(&mut story, 9, said(locked));
    at(&mut story, 10, job(9, "playwright test", Step::Queued));
    for minute in 11..14 {
        at(&mut story, minute, did("BashOutput bash_3"));
    }
    story
}

#[test]
fn a_retry_that_waits_leaves_the_fix_unverified() {
    let story = until_the_retry();
    let live = [waits(9, "earlier waiter")];
    let seen = story.overview(&Standing::GoesOn, STARTED, &live);
    assert_eq!(seen.state, queued("playwright test", "earlier waiter"));
    assert_eq!(seen.since, STARTED + 600);
    let latest = "I hold a lock while a number is taken.";
    assert_eq!(text(seen.latest.as_ref()), Some(latest));
    let blocker = "integration fails on two concurrent ticket requests.";
    assert_eq!(text(seen.blocker.as_ref()), Some(blocker));
    assert_eq!(
        points(&seen),
        ["passed cargo test", "failed playwright test"]
    );
    let next = "publish the package once the integration tests pass.";
    assert_eq!(text(seen.next.as_ref()), Some(next));

    let polls = story.rows().last().unwrap();
    assert_eq!((polls.count, &polls.what), (3, &did("BashOutput bash_3")));
    let range = (STARTED + 11 * 60, STARTED + 13 * 60);
    assert_eq!((polls.from, polls.to), range);
}

#[test]
fn a_retry_that_passes_settles_the_failure_and_the_blocker() {
    let mut story = until_the_retry();
    at(&mut story, 20, job(9, "playwright test", Step::Started));
    let seen = story.overview(&Standing::GoesOn, STARTED, &[runs(9)]);
    assert_eq!(seen.state, checking("playwright test"));
    assert_eq!(seen.since, STARTED + 20 * 60);
    assert!(seen.blocker.is_some());

    at(&mut story, 25, job(9, "playwright test", Step::Passed));
    let seen = overview(&story);
    let state = (seen.state.clone(), seen.since);
    assert_eq!(state, (State::Working, STARTED + 25 * 60));
    assert_eq!(seen.blocker, None);
    assert_eq!(
        points(&seen),
        ["passed cargo test", "passed playwright test"]
    );

    // It ends without a word about the publication, so nothing here has one either.
    at(&mut story, 26, said("Two requests get two tickets now."));
    let seen = story.overview(&Standing::Answered, STARTED, &[]);
    assert_eq!((&seen.state, &seen.next), (&State::Answered, &None));
    assert_eq!(
        points(&seen),
        ["passed cargo test", "passed playwright test"]
    );
    assert!(!format!("{seen:?}").contains("publish"), "{seen:?}");
}

#[test]
fn a_retry_that_fails_stays_visible() {
    let mut story = until_the_retry();
    at(&mut story, 20, job(9, "playwright test", Step::Started));
    at(&mut story, 25, job(9, "playwright test", Step::Failed));
    for step in 1..=9 {
        at(
            &mut story,
            25 + step,
            said(&format!("Next: try idea {step}.")),
        );
        at(&mut story, 25 + step, job(10, "cargo check", Step::Passed));
    }
    let seen = overview(&story);
    assert_eq!(
        points(&seen),
        [
            "passed cargo test", "failed playwright test", "passed cargo check"
        ]
    );
    let failure = seen.points.iter().find(|it| it.mark == Mark::Failed);
    assert_eq!(failure.unwrap().at, STARTED + 25 * 60);
    assert!(!points(&seen).concat().contains("publish"));
}

#[test]
fn what_is_written_about_a_command_proves_nothing_once_the_gate_does_not_know_it() {
    for step in [Step::Queued, Step::Started] {
        let story = story([said("I look."), job(7, "cargo test", step)]);
        let seen = overview(&story);
        assert_eq!((seen.state, seen.since), (State::Working, STARTED + 2));
        assert_eq!(seen.points, []);
        // Nor does it matter what the gate says about others.
        let others: [Live; 2] = [waits(8, "earlier waiter"), runs(9)];
        let seen = story.overview(&Standing::GoesOn, STARTED, &others);
        assert_eq!(seen.state, State::Working);
    }
}

#[test]
fn a_command_that_waits_says_more_than_one_that_runs() {
    let story = story([
        job(7, "cargo check", Step::Started),
        job(8, "cargo test", Step::Queued),
    ]);
    let live = [runs(7), waits(8, "check slot busy")];
    let seen = story.overview(&Standing::GoesOn, STARTED, &live);
    let state = queued("cargo test", "check slot busy");
    assert_eq!((seen.state, seen.since), (state, STARTED + 2));
    let seen = story.overview(&Standing::GoesOn, STARTED, &live[..1]);
    assert_eq!(seen.state, checking("cargo check"));
}

#[test]
fn a_deferred_command_is_neither_a_success_nor_a_failure() {
    let story = story([
        said("Blocked: no key."),
        job(7, "cargo test", Step::Queued),
        job(7, "cargo test", Step::Deferred),
    ]);
    let seen = story.overview(&Standing::GoesOn, STARTED, &[waits(7, "late")]);
    assert_eq!((seen.state, seen.since), (State::Working, STARTED + 3));
    assert_eq!(seen.points, []);
    assert!(seen.blocker.is_some());
}

#[test]
fn a_run_that_ends_without_the_result_of_a_check_says_so() {
    let end = |story: &Story| {
        let seen = story.overview(&Standing::Answered, STARTED, &[]);
        seen.unfinished
    };
    for step in [Step::Queued, Step::Started, Step::Deferred] {
        let mut story = story([job(7, "cargo test", step), said("All done.")]);
        assert_eq!(overview(&story).unfinished, Vec::<String>::new());
        assert_eq!(end(&story), ["cargo test"]);
        // Another check changes nothing, and the same one settles it, also from another process.
        at(&mut story, 1, job(8, "cargo fmt", Step::Failed));
        assert_eq!(end(&story), ["cargo test"]);
        at(&mut story, 2, job(9, "cargo test", Step::Passed));
        assert_eq!(end(&story), Vec::<String>::new());
    }
}

#[test]
fn a_check_that_passes_elsewhere_does_not_settle_a_failure() {
    let mut story = story([
        job_of(1, 7, "npm test", Step::Failed),
        job_of(2, 8, "npm test", Step::Passed),
    ]);
    let seen = points(&overview(&story));
    assert_eq!(seen, ["failed npm test", "passed npm test"]);
    at(&mut story, 1, job_of(1, 9, "npm test", Step::Passed));
    let seen = points(&overview(&story));
    assert_eq!(seen, ["passed npm test", "passed npm test"]);
}

#[test]
fn a_run_that_is_over_says_how_it_ended() {
    let story = story([
        said("Next: more."),
        job(7, "cargo test", Step::Started),
        What::Thought("Hm.".to_owned()),
    ]);
    let reason = "its time was up".to_owned();
    for (standing, state) in [
        (Standing::Answered, State::Answered),
        (Standing::Failed(reason.clone()), State::Failed(reason)),
        (Standing::Stopped, State::Stopped),
    ] {
        let seen = story.overview(&standing, STARTED, &[runs(7)]);
        assert_eq!((seen.state, seen.since), (state, STARTED + 3));
        assert_eq!((seen.next, seen.blocker), (None, None));
        assert_eq!(seen.unfinished, ["cargo test"]);
    }
    let nothing = Story::default().overview(&Standing::Stopped, STARTED, &[]);
    assert_eq!((nothing.state, nothing.since), (State::Stopped, STARTED));
}

#[test]
fn a_run_that_ends_blocked_still_shows_it() {
    let mut story = story([said("I look."), said("Blocked: the registry refuses me.")]);
    assert_eq!(text(overview(&story).latest.as_ref()), Some("I look."));
    let end = |story: &Story| story.overview(&Standing::Answered, STARTED, &[]);
    let seen = end(&story);
    let last = "Blocked: the registry refuses me.";
    assert_eq!(text(seen.latest.as_ref()), Some(last));
    assert_eq!(seen.blocker, None);

    at(&mut story, 2, said("Not published.\nBlocked: no key"));
    let last = "Not published.\nBlocked: no key";
    // Another check has nothing to do with the key.
    at(&mut story, 3, job(7, "cargo fmt", Step::Passed));
    assert_eq!(text(end(&story).latest.as_ref()), Some(last));
    at(&mut story, 4, said("Not published."));
    let last = "Not published.";
    assert_eq!(text(end(&story).latest.as_ref()), Some(last));
}

#[test]
fn a_blocker_lasts_until_something_shows_that_it_is_over() {
    let after = |what: What| {
        let mut story = story([said("Blocked: no key.")]);
        at(&mut story, 1, what);
        overview(&story).blocker
    };
    let text = "no key.".to_owned();
    let blocker = Some(Note {
        at: STARTED + 1,
        text,
    });
    for what in [
        said("Still at it."),
        said("Next: ask for one."),
        said("Done:"),
        did("Bash ls"),
        said("Blocked:"),
        job(7, "cargo test", Step::Failed),
        job(7, "cargo test", Step::Passed),
    ] {
        assert_eq!(after(what.clone()), blocker, "{what:?}");
    }
    for what in [
        said("Done: found the key."),
        said("Blocked: none."),
        said("Blocked: **none** at the moment."),
        said("Blocked: No blockers."),
    ] {
        assert_eq!(after(what.clone()), None, "{what:?}");
    }
    // One message can say both, in any order.
    let both = after(said("Blocked: no lock\nDone: found the key."));
    assert_eq!(both.unwrap().text, "no lock");
}

#[test]
fn trouble_lasts_until_the_worker_goes_on() {
    for next in [did("Bash ls"), said("Done: found it.")] {
        let mut story = story([failed("denied"), failed("no such file")]);
        let trouble = overview(&story).trouble;
        let text = "no such file".to_owned();
        let expected = Note {
            at: STARTED + 2,
            text,
        };
        assert_eq!(trouble, Some(expected));
        at(&mut story, 1, next);
        assert_eq!(overview(&story).trouble, None);
    }
}

#[test]
fn a_command_that_fails_in_the_gate_is_told_once() {
    let mut story = story([job(7, "cargo test", Step::Failed), failed("Exit code 101")]);
    let seen = overview(&story);
    assert_eq!(points(&seen), ["failed cargo test"]);
    assert_eq!(seen.trouble, None);
    // The next one is about something else.
    at(&mut story, 1, failed("no such file"));
    let trouble = overview(&story).trouble;
    assert_eq!(text(trouble.as_ref()), Some("no such file"));
}

#[test]
fn the_tool_that_the_end_of_a_run_breaks_off_is_no_trouble() {
    let story = story([did("Bash cargo test"), failed("The tool use was rejected")]);
    let reason = Standing::Failed("its time was up".to_owned());
    for standing in [reason, Standing::Stopped] {
        let seen = story.overview(&standing, STARTED, &[]);
        assert_eq!(seen.trouble, None);
    }
}

#[test]
fn a_thought_counts_until_the_worker_says_something() {
    let thought = |text: &str| What::Thought(text.to_owned());
    let mut story = story([
        said("I look."),
        thought("The cache is stale."),
        thought(" "),
    ]);
    let seen = overview(&story);
    assert_eq!(text(seen.latest.as_ref()), Some("I look."));
    assert_eq!(text(seen.thought.as_ref()), Some("The cache is stale."));
    let end = story.overview(&Standing::Answered, STARTED, &[]);
    assert_eq!(end.thought, None);
    at(&mut story, 1, said("The cache was stale."));
    assert_eq!(overview(&story).thought, None);
}

#[test]
fn a_worker_without_markers_has_its_earlier_openings_as_points() {
    let mut story = story([
        said("I found the cause. It is the cache."),
        job(7, "cargo test", Step::Failed),
        said("The cache is gone."),
        said("I write the report."),
    ]);
    let seen = overview(&story);
    let expected = [
        "says I found the cause.", "failed cargo test", "says The cache is gone.",
    ];
    assert_eq!(points(&seen), expected);
    assert_eq!(text(seen.latest.as_ref()), Some("I write the report."));
    // Whoever knows the markers says with them what is done.
    at(&mut story, 1, said("Done: removed the cache."));
    let expected = ["failed cargo test", "says removed the cache."];
    assert_eq!(points(&overview(&story)), expected);
}

#[test]
fn a_silent_worker_has_a_state_and_nothing_else() {
    let story = story([did("Bash ls"), What::Thought("Hm.".to_owned())]);
    let seen = overview(&story);
    assert_eq!((seen.state, seen.since), (State::Working, STARTED));
    assert_eq!((seen.latest, seen.blocker, seen.next), (None, None, None));
    assert_eq!((seen.trouble, seen.points, seen.earlier), (None, vec![], 0));
}

#[test]
fn six_points_stay_and_every_command_that_fails() {
    let done = |step| said(&format!("Done: step {step}"));
    let check = |step| job(7, "cargo check", step);
    let mut story = story([check(Step::Failed), job(8, "cargo test", Step::Failed)]);
    for step in 1..=20 {
        at(&mut story, step, done(step));
    }
    let seen = overview(&story);
    let last = (15..=20).map(|step| format!("says step {step}"));
    let last: Vec<_> = last.collect();
    let expected = [
        &["failed cargo check", "failed cargo test"].map(str::to_owned)[..],
        &last,
    ];
    assert_eq!(points(&seen), expected.concat());
    assert_eq!(seen.earlier, 14);

    // One that fails again moves, and one that passes takes the place of its failure.
    at(&mut story, 21, check(Step::Failed));
    at(&mut story, 22, job(8, "cargo test", Step::Passed));
    let seen = overview(&story);
    let expected = [
        &last[2..],
        &["failed cargo check", "passed cargo test"].map(str::to_owned),
    ];
    assert_eq!(points(&seen), expected.concat());
    assert_eq!(seen.earlier, 16);
}

#[test]
fn results_that_are_settled_make_room_for_older_points() {
    let mut events = vec![];
    events.extend((1..=6).map(|step| said(&format!("Done: step {step}"))));
    for step in [Step::Passed, Step::Failed] {
        events.extend(["a", "b", "c"].map(|command| job(7, command, step)));
    }
    let mut story = story(events);
    for command in ["a", "b", "c"] {
        at(&mut story, 1, job(7, command, Step::Passed));
    }
    let seen = overview(&story);
    let expected = [
        "says step 4", "says step 5", "says step 6", "passed a", "passed b", "passed c",
    ];
    assert_eq!(
        (points(&seen).as_slice(), seen.earlier),
        (&expected.map(str::to_owned)[..], 3)
    );
}

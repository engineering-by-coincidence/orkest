//! What a worker says, taken apart.

use super::{overview, points, said, story, text};

/// The text of an overview after this message alone.
fn latest(message: &str) -> Option<String> {
    let seen = overview(&story([said(message)]));
    text(seen.latest.as_ref()).map(str::to_owned)
}

#[test]
fn a_marker_can_be_a_list_item_or_have_bold_letters() {
    for line in [
        "Done: fixed it", "done:fixed it", "  DONE:  fixed it", "- Done: fixed it",
        "* **Done:** fixed it", "**Done**: fixed it", "**Done: fixed it**", "2. Done: fixed it",
        "__Done:__ fixed it", "### Done: fixed it", "Done:\n\n- fixed it",
        "**Done:**\n1. fixed it",
    ] {
        let seen = overview(&story([said(line)]));
        assert_eq!(points(&seen), ["says fixed it"], "{line}");
        assert_eq!(text(seen.latest.as_ref()), Some("Done: fixed it"), "{line}");
    }
    for line in [
        "I am done: fixed it", "Done fixed it", "Next steps: fix it", "Undone: it",
    ] {
        let seen = overview(&story([said(line)]));
        assert_eq!((seen.points, seen.next), (vec![], None), "{line}");
        assert_eq!(text(seen.latest.as_ref()), Some(line));
    }
}

#[test]
fn bold_letters_inside_a_marked_line_stay() {
    let seen = overview(&story([said("**Done:** fixed the **last** one")]));
    assert_eq!(points(&seen), ["says fixed the **last** one"]);
}

#[test]
fn a_marker_can_be_the_heading_of_a_list() {
    let report = "Done:\n- the lock\n- the test\n\nBlocked:\n- no key\n- no network\n\
        Next: none\nThat is all.\n- And this is no part of it.";
    let seen = overview(&story([said("Next: go on"), said(report)]));
    assert_eq!(points(&seen), ["says the lock", "says the test"]);
    assert_eq!(text(seen.blocker.as_ref()), Some("no key; no network"));
    assert_eq!(seen.next, None);
    let rest = "That is all.\n- And this is no part of it.";
    assert_eq!(text(seen.latest.as_ref()), Some(rest));
    let other = "Done:\n## Files\n- a.txt";
    let seen = overview(&story([said(other)]));
    assert_eq!(
        (seen.points, text(seen.latest.as_ref())),
        (vec![], Some("- a.txt"))
    );
}

#[test]
fn a_marker_can_be_the_heading_of_a_paragraph() {
    let report = "I look.\n\n**Blocked:**\nThe registry\nrefuses my token.\n\nNext:\n\nAsk for one.\n\
        - And this is no part of it.";
    let seen = overview(&story([said("Blocked: no network"), said(report)]));
    let blocker = "The registry refuses my token.";
    assert_eq!(text(seen.blocker.as_ref()), Some(blocker));
    assert_eq!(text(seen.next.as_ref()), Some("Ask for one."));
    let rest = "I look.\n- And this is no part of it.";
    assert_eq!(text(seen.latest.as_ref()), Some(rest));
}

#[test]
fn only_a_word_for_nothing_means_that_nothing_is_blocked() {
    for (line, blocker) in [
        ("none", None),
        ("**None.**", None),
        ("nothing right now", None),
        ("Not blocked.", None),
        ("Nothing works", Some("Nothing works")),
        ("none of the tests run", Some("none of the tests run")),
        ("no key yet", Some("no key yet")),
    ] {
        let seen = overview(&story([said(&format!("Blocked: {line}"))]));
        assert_eq!(text(seen.blocker.as_ref()), blocker, "{line}");
    }
}

#[test]
fn the_latest_is_all_but_the_markers() {
    let message = "## Report\n\nDone: a\nI fixed\n  the lock.\nNext: b\nIt holds.\n\nTwo tests fail:\n\
        - one\n- two";
    let expected = "I fixed the lock. It holds.\nTwo tests fail:\n- one\n- two";
    assert_eq!(latest(message).unwrap(), expected);
    assert_eq!(latest("Fixed.\n# More\nText.").unwrap(), "Fixed.\nText.");
    // Nobody reads all of a long one here.
    let long = latest(&"Line.\n\n".repeat(10_000)).unwrap();
    assert!((2000..2100).contains(&long.len()), "{}", long.len());
}

#[test]
fn a_long_text_is_cut_at_a_word() {
    let cut = latest(&"wörd ".repeat(200)).unwrap();
    assert_eq!(cut, format!("{}...", ["wörd"; 80].join(" ")));
    let cut = latest(&"ö".repeat(1000)).unwrap();
    assert_eq!(cut, format!("{}...", "ö".repeat(400)));
    let exact = "ö".repeat(400);
    assert_eq!(latest(&exact).unwrap(), exact);
    let done = format!("Done: {}", "word ".repeat(200));
    let seen = overview(&story([said(&done)]));
    assert_eq!(seen.points[0].text.len(), 80 * 5 - 1 + 3);
}

#[test]
fn an_opening_is_one_whole_sentence() {
    for (message, opening) in [
        (
            "Fixed look.rs, e.g. the lock. Then more.",
            "Fixed look.rs, e.g. the lock.",
        ),
        ("Is it 1.5 times faster? Yes.", "Is it 1.5 times faster?"),
        ("1. The lock. 2. The test.", "The lock."),
        ("No end\nin sight", "No end in sight"),
    ] {
        let seen = overview(&story([said(message), said("More.")]));
        assert_eq!(points(&seen), [format!("says {opening}")]);
    }
}

#[test]
fn a_message_of_markers_alone_is_the_latest_update() {
    let report = "Done: the lock\nDone: the test\nNext: the docs";
    let seen = overview(&story([said("I look."), said(report)]));
    let latest = "Done: the lock; the test\nNext: the docs";
    assert_eq!(text(seen.latest.as_ref()), Some(latest));
    // What blocks it is shown as that, and "none" is no news.
    let seen = overview(&story([
        said("I look."),
        said("Blocked: no key\nNext: none"),
    ]));
    assert_eq!(text(seen.latest.as_ref()), Some("I look."));
}

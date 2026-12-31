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
        assert_eq!(seen.latest, None, "{line}");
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
    let rest = "That is all. - And this is no part of it.";
    assert_eq!(text(seen.latest.as_ref()), Some(rest));
    let other = "Done:\n## Files\n- a.txt";
    let seen = overview(&story([said(other)]));
    assert_eq!(
        (seen.points, text(seen.latest.as_ref())),
        (vec![], Some("- a.txt"))
    );
}

#[test]
fn the_latest_is_the_first_paragraph_without_markers() {
    let message = "## Report\n\nDone: a\nI fixed\n  the lock.\nNext: b\nIt holds.\n\nMore.";
    assert_eq!(latest(message).unwrap(), "I fixed the lock. It holds.");
    assert_eq!(latest("Fixed.\n# More\nText.").unwrap(), "Fixed.");
    // What has nothing but markers does not hide what was said before.
    let seen = overview(&story([said("I look."), said("Next: b")]));
    assert_eq!(text(seen.latest.as_ref()), Some("I look."));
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

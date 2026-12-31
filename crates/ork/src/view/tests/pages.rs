//! What someone does with the pages, and the two that grow.

use std::fmt::Write;
use std::ops::Range;
use std::path::Path;

use ork_delegation::{Event, Live, Seen, Standing, Step, What};

use super::{NOW, START, clouds, job, row, show};
use crate::view::text::{Line, Tone};
use crate::view::{Key, Page, Scroll, View, activity};

#[test]
fn the_activity_has_all_that_was_said_and_the_time_of_what_was_folded() {
    let (_, mut rows) = clouds();
    rows.push(row(3100, What::Told("Use\n\nthe cache.".to_owned())));
    rows.push(row(
        3700,
        job("cargo test --package a-long-name", Step::Failed),
    ));
    let lines = |width| {
        let lines = rows
            .iter()
            .flat_map(|row| activity::full(row, START, width));
        let lines: Vec<_> = lines.collect();
        show(&lines, (width, lines.len()))
    };
    let wide = r"
  1:00   • I look at the shader.
 35:00   - command_execution gh pr checks
           15 times, last 45:00
 45:28   • Updated regression coverage
 50:00   ! exit code 1
 50:14   ○ gradle test waits
 51:40   > Use

           the cache.
 61:40   ✗ cargo test --package a-long-name failed
";
    assert_eq!(lines(80), wide);
    let narrow = r"
 1:00 • I look at the
        shader.
35:00 - command_executi…
        15 times, last…
45:28 • Updated
        regression
        coverage
50:00 ! exit code 1
50:14 ○ gradle te… waits
51:40 > Use

        the cache.
61:40 ✗ cargo te… failed
";
    assert_eq!(lines(24), narrow);
}

/// A run with a log of this many lines, on the page with the raw output.
fn raw(count: usize) -> View {
    let mut view = View::new("Fix it.".to_owned(), START, Standing::GoesOn, None);
    view.press(Key::Open(Page::Raw));
    log(&mut view, 0..count);
    view
}

fn log(view: &mut View, numbers: Range<usize>) {
    let mut log = String::new();
    for number in numbers {
        writeln!(log, " 0:{number:02} line {number}").unwrap();
    }
    let seen = Seen {
        log,
        ..Seen::default()
    };
    view.hear(seen, None);
}

/// The numbers of the lines on the screen, and what is said about the rest.
fn seen(view: &mut View, size: (usize, usize)) -> (Vec<usize>, String) {
    let screen = view.screen(size, NOW);
    let lines = screen.iter().map(Line::text);
    let numbers = lines.filter_map(|it| it.rsplit_once("line ")?.1.trim_end().parse().ok());
    let below = screen.iter().map(Line::text).find(|it| it.contains('↓'));
    let below = below.filter(|it| it.contains("more")).unwrap_or_default();
    (numbers.collect(), below.trim().to_owned())
}

const SMALL: (usize, usize) = (60, 8);

#[test]
fn a_page_that_grows_stays_at_its_end_until_someone_scrolls_up() {
    let mut view = raw(20);
    assert_eq!(
        seen(&mut view, SMALL),
        (vec![15, 16, 17, 18, 19], String::new())
    );
    log(&mut view, 20..21);
    assert_eq!(seen(&mut view, SMALL).0, [16, 17, 18, 19, 20]);

    view.press(Key::Scroll(Scroll::Up));
    let below = "↓ 1 more line, G for the newest".to_owned();
    assert_eq!(seen(&mut view, SMALL), (vec![15, 16, 17, 18, 19], below));
    log(&mut view, 21..23);
    let below = "↓ 3 more lines, G for the newest".to_owned();
    assert_eq!(seen(&mut view, SMALL), (vec![15, 16, 17, 18, 19], below));

    for (scroll, first) in [
        (Scroll::PageUp, 11),
        (Scroll::Start, 0),
        (Scroll::Up, 0),
        (Scroll::Down, 1),
        (Scroll::PageDown, 5),
        (Scroll::End, 18),
    ] {
        view.press(Key::Scroll(scroll));
        assert_eq!(seen(&mut view, SMALL).0.first(), Some(&first), "{scroll:?}");
    }
    log(&mut view, 23..24);
    assert_eq!(seen(&mut view, SMALL).0, [19, 20, 21, 22, 23]);
}

#[test]
fn each_page_keeps_its_place_and_so_does_another_size() {
    let mut view = raw(40);
    seen(&mut view, SMALL);
    view.press(Key::Scroll(Scroll::Start));
    (0..12).for_each(|_| view.press(Key::Scroll(Scroll::Down)));
    assert_eq!(seen(&mut view, SMALL).0.first(), Some(&12));
    for (key, mark) in [
        (Key::Next, "[1 Overview]"),
        (Key::Next, "[2 Activity]"),
        (Key::Previous, "[1 Overview]"),
        (Key::Previous, "[3 Raw output]"),
    ] {
        view.press(key);
        let screen = view.screen(SMALL, NOW);
        assert!(screen.last().unwrap().text().contains(mark), "{mark}");
    }
    assert_eq!(seen(&mut view, SMALL).0.first(), Some(&12));
    // Each line of the log takes two lines here.
    let screen = view.screen((10, 8), NOW);
    assert_eq!(screen.get(1).unwrap().text(), " 0:12 line");
    assert_eq!(seen(&mut view, SMALL).0.first(), Some(&12));
}

#[test]
fn the_raw_output_is_the_log_with_its_thoughts_dimmed() {
    let mut view = raw(0);
    // The last line has no end yet.
    for part in [
        " 0:05 thinking: First.\n\n      Sec",
        "ond.\n 0:06 a\tb\n 0:07 -",
    ] {
        let seen = Seen {
            log: part.to_owned(),
            ..Seen::default()
        };
        view.hear(seen, None);
    }
    let screen = view.screen((40, 10), NOW);
    let text: Vec<_> = screen.iter().skip(1).take(5).map(Line::text).collect();
    assert_eq!(text, [" 0:05 First.", "", "      Second.", " 0:06 a b", ""]);
    let tone = |words| screen.iter().find_map(|line| line.tone_of(words));
    assert_eq!(tone("First."), Some(Tone::Dim));
    assert_eq!(tone("Second."), Some(Tone::Dim));
    assert_eq!(tone(" 0:06 a"), Some(Tone::Plain));
}

#[test]
fn news_reaches_the_pages() {
    let mut view = View::new("Fix it.".to_owned(), START, Standing::GoesOn, None);
    view.press(Key::Open(Page::Activity));
    view.screen(SMALL, NOW);
    let event = Event {
        at: START + 65,
        what: What::Said("I look.".to_owned()),
    };
    let seen = Seen {
        events: vec![event],
        ..Seen::default()
    };
    let live = Live {
        pid: 7,
        waits_for: None,
    };
    view.hear(seen, Some(vec![live]));
    let screen = view.screen(SMALL, NOW);
    assert_eq!(screen.get(1).unwrap().text(), "  1:05   • I look.");
}

#[test]
fn the_time_of_a_run_stops_with_it_and_is_not_made_up() {
    for (standing, seconds, time) in [
        (Standing::GoesOn, None, " 1h 04m"),
        (Standing::Answered, Some(300), " 5m"),
        (Standing::Stopped, None, "Fix it."),
    ] {
        let mut view = View::new("Fix it.".to_owned(), START, standing, seconds);
        let screen = view.screen(SMALL, NOW);
        let first = screen.first().unwrap().text();
        assert!(first.trim_end().ends_with(time), "{first}");
    }
}

#[test]
fn a_use_of_a_tool_is_shown_without_what_is_the_same_in_all() {
    let directory = Path::new("/home/dev/website");
    let view = View::new("Fix it.".to_owned(), START, Standing::GoesOn, None);
    let mut view = view.within(directory);
    view.press(Key::Open(Page::Activity));
    let calls = [
        ("view_file /home/dev/website/src/a.rs", "view_file src/a.rs"),
        ("Bash cat '/home/dev/website/a b'", "Bash cat 'a b'"),
        ("Bash ls /home/dev/website/", "Bash ls ./"),
        (
            "Bash ls /mnt/home/dev/website/src",
            "Bash ls /mnt/home/dev/website/src",
        ),
        (
            "Read /home/dev/website-2/a.rs",
            "Read /home/dev/website-2/a.rs",
        ),
        (
            "command_execution /bin/zsh -lc 'cargo test'",
            "command_execution cargo test",
        ),
        (
            "Bash /bin/zsh -lc 'cargo test'",
            "Bash /bin/zsh -lc 'cargo test'",
        ),
    ];
    let events = calls.map(|(call, _)| Event {
        at: START,
        what: What::Did(call.to_owned()),
    });
    let seen = Seen {
        events: events.into(),
        ..Seen::default()
    };
    view.hear(seen, None);
    let screen = view.screen((80, 12), NOW);
    let shown: Vec<_> = screen.iter().map(Line::text).collect();
    for (_, short) in calls {
        let row = format!("  0:00   - {short}");
        assert!(shown.contains(&row), "{row}: {shown:?}");
    }
}

#[test]
fn a_page_can_be_opened_and_scrolled_at_once() {
    let mut view = raw(0);
    view.press(Key::Open(Page::Overview));
    view.screen(SMALL, NOW);
    log(&mut view, 0..40);
    view.press(Key::Open(Page::Raw));
    view.press(Key::Scroll(Scroll::Start));
    assert_eq!(seen(&mut view, SMALL).0.first(), Some(&0));
}

#[test]
fn letters_that_turn_the_text_around_are_left_out() {
    let line = Line::of(Tone::Plain, "a\u{202e}b\u{2066}c\u{2069}\x1bd");
    assert_eq!(line.text(), "abcd");
}

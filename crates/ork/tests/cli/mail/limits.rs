//! How much mail an agent gets at once, how often it starts a turn, and how long it is kept.

use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::{FROM, TO, mail, two, unread};
use crate::harness::{agent, command, event, name, prompt, send, stop};
use crate::support::Sandbox;

#[test]
fn two_agents_cannot_keep_each_other_going() {
    let sandbox = two("claude-code");
    let to = name(&sandbox, TO);
    let note = "it has got many from you in the last minutes";
    for _ in 0..8 {
        let sent = mail(&sandbox, &[&to, "and another thing"]);
        assert!(!sent.stdout.contains(note), "{}", sent.stdout);
        let stop = stop("claude-code", TO);
        assert!(send(&sandbox, "claude-code", &stop).is_some());
    }
    let sent = mail(&sandbox, &[&to, "and another thing"]);
    assert!(sent.stdout.contains(note), "{}", sent.stdout);
    assert_eq!(
        send(&sandbox, "claude-code", &stop("claude-code", TO)),
        None
    );
    assert!(send(&sandbox, "claude-code", &prompt("claude-code", TO, "/")).is_some());
}

#[test]
fn a_hook_hands_over_as_much_as_a_harness_shows() {
    let sandbox = two("claude-code");
    let to = name(&sandbox, TO);
    for letter in ["a", "b", "c"] {
        mail(&sandbox, &[&to, &letter.repeat(4000)]);
    }
    let stop = stop("claude-code", TO);
    let shown = || {
        let text = send(&sandbox, "claude-code", &stop).unwrap_or_default();
        assert!(text.len() < 10_000, "{}", text.len());
        ["aaa", "bbb", "ccc"].map(|letters| text.contains(letters))
    };
    assert_eq!(shown(), [true, true, false]);
    assert_eq!(shown(), [false, false, true]);
    assert_eq!(shown(), [false; 3]);
}

#[test]
fn the_first_prompt_leaves_room_for_the_list_of_others() {
    let sandbox = Sandbox::new();
    for id in ["a", "b", "c", "d", FROM] {
        send(&sandbox, "codex", &prompt("codex", id, "/"));
        let focus = agent(&sandbox, "codex", id, &["focus", &"x".repeat(90)]).run();
        assert_eq!(focus.code, Some(0), "{}", focus.stderr);
    }
    let start = event("SessionStart", TO, json!({ "source": "startup" }));
    send(&sandbox, "claude-code", &start);
    let to = name(&sandbox, TO);
    for letter in ["a", "b"] {
        mail(&sandbox, &[&to, &letter.repeat(4300)]);
    }
    let shown = |event: &Value| {
        let text = send(&sandbox, "claude-code", event).unwrap();
        assert!(text.len() < 10_000, "{}", text.len());
        ["aaa", "bbb"].map(|letters| text.contains(letters))
    };
    let first = prompt("claude-code", TO, "/");
    assert_eq!(shown(&first), [true, false]);
    assert_eq!(shown(&command("claude-code", TO, "ls")), [false, true]);
}

#[test]
fn a_message_that_does_not_fit_beside_the_list_comes_with_the_next_hook() {
    let sandbox = Sandbox::new();
    let caption = "é".repeat(100);
    for count in 0..25 {
        let id = format!("session-{count}");
        send(&sandbox, "codex", &prompt("codex", &id, "/"));
        agent(&sandbox, "codex", &id, &["focus", &caption]).run();
    }
    send(&sandbox, "codex", &prompt("codex", FROM, "/bin"));
    let start = event("SessionStart", TO, json!({ "source": "startup" }));
    send(&sandbox, "claude-code", &start);
    mail(&sandbox, &[&name(&sandbox, TO), &"a".repeat(5900)]);

    let text = send(&sandbox, "claude-code", &prompt("claude-code", TO, "/")).unwrap();
    assert!(text.len() < 10_000, "{}", text.len());
    assert_eq!(text.matches(&caption).count(), 20);
    assert!(
        text.contains("\n- 5 more: see the ork tool `status`\n"),
        "{text}"
    );
    assert!(!text.contains("aaa"), "{text}");
    let text = send(&sandbox, "claude-code", &command("claude-code", TO, "ls")).unwrap();
    assert!(text.contains(&"a".repeat(5900)), "{text}");
}

#[test]
fn many_short_lines_count_with_their_marks() {
    let sandbox = two("claude-code");
    let to = name(&sandbox, TO);
    let send_lines = |count: usize| {
        let text = "a\n".repeat(count);
        let command = ["mail", "send", &to, "-"];
        agent(&sandbox, "codex", FROM, &command).input(&text).run()
    };
    let refused = send_lines(1501);
    let reason =
        "its reader would get 6003 bytes, and 6000 fit; put it into a file and send the path";
    let expected = format!("error: could not send the message: {reason}\n");
    assert_eq!(refused.stderr, expected);
    assert_eq!(send_lines(1500).code, Some(0));
    let text = send(&sandbox, "claude-code", &stop("claude-code", TO)).unwrap();
    assert!(text.len() < 10_000, "{}", text.len());
}

#[test]
fn a_message_is_forgotten_after_a_week() {
    let sandbox = two("claude-code");
    let to = name(&sandbox, TO);
    mail(&sandbox, &[&to, "old"]);
    mail(&sandbox, &[&to, "new"]);
    let mailbox = fs::read_dir(sandbox.ork_home().join("mail")).unwrap();
    let mailbox = mailbox.last().unwrap().unwrap().path();
    let messages = || {
        let files = fs::read_dir(&mailbox)
            .unwrap()
            .map(|file| file.unwrap().path());
        let mut files: Vec<PathBuf> = files.filter(|path| path.is_file()).collect();
        files.sort();
        files
    };
    let [old, _] = &messages()[..] else {
        panic!("two messages were sent");
    };
    let sent = u64::from_str_radix(old.file_stem().unwrap().to_str().unwrap(), 16).unwrap();
    let week = 7 * 24 * 60 * 60 * 1000;
    fs::rename(old, mailbox.join(format!("{:x}.json", sent - week - 1))).unwrap();
    mail(&sandbox, &[&to, "newer"]);
    assert_eq!(messages().len(), 2);
    let texts: Vec<_> = unread(&sandbox, "claude-code")
        .iter()
        .map(|it| it["text"].clone())
        .collect();
    assert_eq!(texts, ["new", "newer"]);
}

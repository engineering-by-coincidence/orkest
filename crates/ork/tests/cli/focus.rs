//! ork focus, and what a session is told that starts beside others.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use serde_json::{Value, json};

use crate::harness::{HARNESSES, access, event, name, prompt, send, session, sessions, stop};
use crate::support::{Run, Sandbox};

const ID: &str = "23718343-d197-4a8d-963a-859400756821";

/// The agent of a Claude Code session says what it does.
fn focus(sandbox: &Sandbox, id: &str, text: &str) -> Run {
    let command = sandbox.prepare(&["focus", text]);
    command.env("CLAUDE_CODE_SESSION_ID", id).run()
}

#[test]
fn a_session_says_what_it_does() {
    for (harness, variable) in HARNESSES {
        let sandbox = Sandbox::new();
        send(&sandbox, harness, &prompt(harness, ID, "/"));
        assert_eq!(session(&sandbox)["focus"], Value::Null);
        let focus = |words: &[&str]| {
            let command = sandbox.prepare(&[&["focus"], words].concat());
            let run = command.env(variable, ID).run();
            assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""));
            run.stdout
        };
        let name = name(&sandbox, ID);
        // Agents forget the quotes.
        let said = focus(&["fixing", "the\nparser"]);
        assert_eq!(said, format!("{name}: fixing the parser\n"));
        assert_eq!(session(&sandbox)["focus"], "fixing the parser");
        let text = sandbox.prepare(&["status"]).env(variable, ID).run().stdout;
        assert!(
            text.starts_with(&format!("{name} (you)  working ")),
            "{text}"
        );
        assert!(text.contains("  fixing the parser\n"), "{text}");

        // It is still there after the next event, and gone when nothing is said.
        send(&sandbox, harness, &prompt(harness, ID, "/"));
        assert_eq!(session(&sandbox)["focus"], "fixing the parser");
        assert_eq!(focus(&[""]), format!("{name} says nothing now\n"));
        assert_eq!(session(&sandbox)["focus"], Value::Null);
    }
}

#[test]
fn the_text_goes_with_its_session() {
    let sandbox = Sandbox::new();
    let files = || {
        let files = fs::read_dir(sandbox.ork_home().join("sessions"));
        files.unwrap().count()
    };
    let start = prompt("claude-code", ID, "/");
    send(&sandbox, "claude-code", &start);
    focus(&sandbox, ID, "fixing the parser");
    assert_eq!(files(), 2);
    let end = event("SessionEnd", ID, Value::Null);
    send(&sandbox, "claude-code", &end);
    assert_eq!(files(), 0);

    // This one is killed: its process is gone. The next one that starts clears away what it left.
    send(&sandbox, "claude-code", &start);
    focus(&sandbox, ID, "fixing the parser");
    change_session(&sandbox, |session| session["process"] = json!(i32::MAX));
    send(&sandbox, "codex", &prompt("codex", "other", "/"));
    assert_eq!(files(), 1);
}

/// Changes what ork has stored about the only session.
fn change_session(sandbox: &Sandbox, change: impl Fn(&mut Value)) {
    let files = fs::read_dir(sandbox.ork_home().join("sessions"));
    let mut files = files.expect("the store exists").flatten();
    let file = files.find(|file| file.path().extension().is_some_and(|it| it == "json"));
    let file = file.expect("a session is stored").path();
    let stored = fs::read(&file).expect("the file is readable");
    let mut session = serde_json::from_slice(&stored).expect("the file is JSON");
    change(&mut session);
    fs::write(file, session.to_string()).expect("the file can be written");
}

#[test]
fn the_inner_one_speaks_when_a_harness_was_started_from_another() {
    for (first, second) in [("claude-code", "codex"), ("codex", "claude-code")] {
        let sandbox = Sandbox::new();
        send(&sandbox, first, &prompt(first, "first", "/"));
        // The clock of ork counts seconds, so the first one starts a minute ago.
        change_session(&sandbox, |session| {
            session["started"] = json!(session["started"].as_u64().unwrap() - 60);
        });
        send(&sandbox, second, &prompt(second, "second", "/"));

        let mut command = sandbox.prepare(&["focus", "fixing the parser"]);
        for (harness, variable) in HARNESSES {
            let ids = [(first, "first"), (second, "second")];
            for (_, id) in ids.iter().filter(|(name, _)| *name == harness) {
                command = command.env(variable, id);
            }
        }
        assert_eq!(command.run().code, Some(0));
        for session in sessions(&sandbox) {
            let is_inner = session["id"] == "second";
            assert_eq!(session["focus"] == Value::Null, !is_inner, "{session}");
        }
    }
}

#[test]
fn a_text_that_cannot_be_set_is_refused_with_the_reason() {
    let sandbox = Sandbox::new();
    let run = sandbox.ork(&["focus", "fixing the parser"]);
    let reason = "error: only the agent of a session can do this, and this command does not come from \
                  one\n";
    assert_eq!((run.code, run.stderr.as_str()), (Some(1), reason));

    let run = focus(&sandbox, ID, "fixing the parser");
    assert_eq!(run.code, Some(1));
    let reason = "error: the hooks have not reported this session";
    assert!(run.stderr.starts_with(reason), "{}", run.stderr);
    assert!(run.stderr.contains("`ork setup --check`"), "{}", run.stderr);

    send(&sandbox, "claude-code", &prompt("claude-code", ID, "/"));
    let run = focus(&sandbox, ID, &"x".repeat(101));
    let reason = "error: could not set the text: it has 101 characters, and 100 fit\n";
    assert_eq!((run.code, run.stderr.as_str()), (Some(1), reason));

    // The sandbox of a harness lets a command read these files, and not write them.
    let store = sandbox.ork_home().join("sessions");
    let allow = |mode| fs::set_permissions(&store, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o500);
    let run = focus(&sandbox, ID, "fixing the parser");
    allow(0o700);
    assert_eq!(run.code, Some(1));
    let way_out = "\nIn a sandbox, use the tools of the MCP server `ork` instead.\n";
    assert!(run.stderr.ends_with(way_out), "{}", run.stderr);
}

#[test]
fn a_session_that_starts_beside_others_is_told_so_once() {
    for (harness, _) in HARNESSES {
        let sandbox = Sandbox::new();
        let start = |id: &str, directory: &str| {
            let harness = if id == "first" {
                "claude-code"
            } else {
                harness
            };
            send(&sandbox, harness, &prompt(harness, id, directory))
        };
        let first_told = start("first", "/").unwrap();
        assert!(!first_told.contains("Other agent sessions"), "{first_told}");
        focus(&sandbox, "first", "fixing the parser");
        let alone = start("elsewhere", "/bin").unwrap();
        // Every harness learns what ork is for; Antigravity also has to run a command so it can be woken.
        assert_eq!(
            alone.contains("This session is called "),
            harness == "antigravity",
            "{alone}"
        );
        assert!(!alone.contains("Other agent sessions"), "{alone}");

        let text = start("second", "/").unwrap();
        let first = name(&sandbox, "first");
        let other = format!("\n- {first} (claude-code, working): fixing the parser\n");
        assert!(text.contains(&other), "{text}");
        assert!(!text.contains(&name(&sandbox, "elsewhere")), "{text}");
        let own = format!("This session is called {}.", name(&sandbox, "second"));
        assert!(text.contains(&own), "{text}");
        for (command, tool) in [
            ("focus '...'", "focus"),
            ("mail send <name> '...'", "mail_send"),
        ] {
            let access = access(harness, command, tool);
            assert!(text.contains(&access), "{access} in {text}");
        }
        assert_eq!(start("second", "/"), None);
        assert_eq!(start("first", "/"), None);
    }
}

#[test]
fn a_codex_session_that_its_user_may_have_just_left_needs_no_question() {
    for (harness, is_idle) in [("codex", true), ("codex", false), ("claude-code", true)] {
        let sandbox = Sandbox::new();
        send(&sandbox, "codex", &prompt("codex", "first", "/"));
        if is_idle {
            send(&sandbox, "codex", &stop("codex", "first"));
        }
        let text = send(&sandbox, harness, &prompt(harness, "second", "/")).unwrap();
        let is_said = text.contains("just left with /clear or /new");
        assert_eq!(is_said, harness == "codex" && is_idle, "{text}");
    }
}

#[test]
fn a_session_that_was_closed_in_between_is_told_again() {
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", "other", "/"));
    let open = |source: &str| {
        let open = event("SessionStart", ID, json!({ "source": source }));
        assert_eq!(
            send(&sandbox, "claude-code", &open).is_some(),
            source == "compact"
        );
        send(&sandbox, "claude-code", &prompt("claude-code", ID, "/"))
    };
    let first = open("startup");
    assert!(first.is_some());
    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", ID, Value::Null),
    );
    assert_eq!(open("resume"), first);
    assert_eq!(open("compact"), None);
}

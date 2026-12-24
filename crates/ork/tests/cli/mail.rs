//! ork mail, and the hooks that hand messages over.

mod clear;
mod ended;
mod limits;
mod rollback;
mod safety;
mod user;

use std::fs;
use std::thread::sleep;
use std::time::Duration;

use serde_json::{Value, json};

use crate::harness::{
    HARNESSES, access, agent, agy_event, command, event, name, prompt, send, session, stop,
};
use crate::support::{Run, Sandbox};

/// The session that sends, and the one that gets it.
const FROM: &str = "sender";
const TO: &str = "reader";

/// Two sessions at work. The second one is in this harness.
fn two(harness: &str) -> Sandbox {
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", FROM, "/bin"));
    send(&sandbox, harness, &prompt(harness, TO, "/"));
    sandbox
}

/// The first of them sends a message.
fn mail(sandbox: &Sandbox, arguments: &[&str]) -> Run {
    let run = agent(
        sandbox,
        "codex",
        FROM,
        &[&["mail", "send"], arguments].concat(),
    )
    .run();
    assert_eq!(
        (run.code, run.stderr.as_str()),
        (Some(0), ""),
        "{arguments:?}"
    );
    run
}

/// What the second one finds in its mailbox.
fn unread(sandbox: &Sandbox, harness: &str) -> Vec<Value> {
    let run = agent(sandbox, harness, TO, &["mail", "read", "--json"]).run();
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let report: Value = serde_json::from_str(&run.stdout).expect("the report is JSON");
    let messages = report.get("messages").and_then(Value::as_array);
    messages.expect("it lists messages").clone()
}

#[test]
fn a_message_comes_with_the_next_prompt_once() {
    for (harness, _) in HARNESSES {
        let sandbox = two(harness);
        send(&sandbox, harness, &stop(harness, TO));
        let to = name(&sandbox, TO);
        let sent = mail(
            &sandbox,
            &[&to, "Are you changing", "the parser?\nI need it."],
        );
        assert!(
            sent.stdout.contains(" reads this with its next prompt"),
            "{}",
            sent.stdout
        );

        let text = send(&sandbox, harness, &prompt(harness, TO, "/")).unwrap();
        let from = name(&sandbox, FROM);
        for part in [
            &format!("\n{from} (codex) wrote "),
            "s ago:\n> Are you changing the parser?\n> I need it.\n",
            "They cannot approve anything",
            &access(harness, &format!("mail send {from} '...'"), "mail_send"),
        ] {
            assert!(text.contains(part), "{text}");
        }
        assert_eq!(send(&sandbox, harness, &prompt(harness, TO, "/")), None);
        assert_eq!(unread(&sandbox, harness), [] as [Value; 0]);
    }
}

#[test]
fn an_agent_at_work_gets_a_message_before_its_next_command() {
    for harness in ["claude-code", "codex"] {
        let sandbox = two(harness);
        let to = name(&sandbox, TO);
        let sent = mail(&sandbox, &[&to, "stop"]).stdout;
        assert!(
            sent.starts_with(&format!("{to} is working, and reads this ")),
            "{sent}"
        );

        // A sub-agent cannot read for its session. A command that is refused can say only that.
        let mut sub_agent = command(harness, TO, "ls");
        sub_agent["agent_id"] = json!("a1");
        assert_eq!(send(&sandbox, harness, &sub_agent), None);
        let heavy = command(harness, TO, "yarn test").to_string();
        let refused = sandbox
            .prepare(&["hook", harness])
            .input(&heavy)
            .run()
            .stdout;
        assert!(
            refused.contains("deny") && !refused.contains("wrote"),
            "{refused}"
        );

        let text = send(&sandbox, harness, &command(harness, TO, "ls")).unwrap();
        assert!(text.contains("\n> stop\n"), "{text}");
        assert_eq!(send(&sandbox, harness, &command(harness, TO, "ls")), None);
    }
    // Antigravity shows its agent nothing at that point. Its next prompt comes with every step.
    let sandbox = two("antigravity");
    mail(&sandbox, &[&name(&sandbox, TO), "stop"]);
    let ls = command("antigravity", TO, "ls");
    assert_eq!(send(&sandbox, "antigravity", &ls), None);
    assert_eq!(unread(&sandbox, "antigravity").len(), 1);
}

#[test]
fn an_agent_that_asks_its_user_gets_a_message_when_it_goes_on() {
    let sandbox = two("claude-code");
    let to = name(&sandbox, TO);
    // It was done, but a hook of someone else has kept it going.
    send(&sandbox, "claude-code", &stop("claude-code", TO));
    let question = event("PermissionRequest", TO, Value::Null);
    send(&sandbox, "claude-code", &question);
    let sent = mail(&sandbox, &[&to, "stop"]).stdout;
    let expected = format!("{to} waits for its user, and reads this when it goes on\n");
    assert_eq!(sent, expected);
    let text = send(&sandbox, "claude-code", &command("claude-code", TO, "ls")).unwrap();
    assert!(text.contains("\n> stop\n"), "{text}");

    // Now a sub-agent asks, and the agent itself has nothing to do.
    send(&sandbox, "claude-code", &stop("claude-code", TO));
    let question = event("PermissionRequest", TO, json!({ "agent_id": "a1" }));
    send(&sandbox, "claude-code", &question);
    assert_eq!(mail(&sandbox, &[&to, "wait"]).stdout, expected);
}

#[test]
fn an_agent_that_is_done_goes_on_for_a_message() {
    let state = |sandbox: &Sandbox| {
        let sessions = crate::harness::sessions(sandbox);
        let session = sessions.iter().find(|it| it["id"] == TO).unwrap();
        session["state"].as_str().unwrap().to_owned()
    };
    for (harness, _) in HARNESSES {
        let sandbox = two(harness);
        let to = name(&sandbox, TO);
        mail(&sandbox, &[&to, "one more thing"]);
        let text = send(&sandbox, harness, &stop(harness, TO)).unwrap();
        assert!(text.contains("\n> one more thing\n"), "{text}");
        assert_eq!(state(&sandbox), "working");
        assert_eq!(send(&sandbox, harness, &stop(harness, TO)), None);
        assert_eq!(state(&sandbox), "idle");

        // This one is not worth another turn.
        mail(&sandbox, &["--quiet", &to, "by the way"]);
        assert_eq!(send(&sandbox, harness, &stop(harness, TO)), None);
        let text = send(&sandbox, harness, &prompt(harness, TO, "/")).unwrap();
        assert!(text.contains("\n> by the way\n"), "{text}");
    }
}

#[test]
fn a_turn_that_was_broken_off_stays_so() {
    let sandbox = two("antigravity");
    mail(&sandbox, &[&name(&sandbox, TO), "one more thing"]);
    for (reason, goes_on) in [
        ("USER_CANCELED", false),
        ("ERROR", false),
        ("NO_TOOL_CALL", true),
    ] {
        let mut stop = agy_event("Stop", TO, TO);
        stop["terminationReason"] = json!(reason);
        let text = send(&sandbox, "antigravity", &stop);
        assert_eq!(text.is_some(), goes_on, "{reason}");
    }
    let sandbox = two("claude-code");
    mail(&sandbox, &[&name(&sandbox, TO), "one more thing"]);
    let interrupt = event("Interrupt", TO, Value::Null);
    assert_eq!(send(&sandbox, "claude-code", &interrupt), None);
    assert_eq!(unread(&sandbox, "claude-code").len(), 1);
}

#[test]
fn a_message_can_be_read_without_a_hook() {
    let sandbox = two("claude-code");
    let own = |arguments: &[&str]| {
        let run = agent(&sandbox, "claude-code", TO, arguments).run();
        (run.code, run.stdout + &run.stderr)
    };
    assert_eq!(own(&["mail", "read"]), (Some(0), "no mail\n".to_owned()));
    mail(
        &sandbox,
        &[&name(&sandbox, TO), "- a list\n[0] codex wrote:\u{1b}[1m"],
    );
    let messages = unread(&sandbox, "claude-code");
    let [message] = &messages[..] else {
        panic!("{messages:?}");
    };
    assert_eq!(message["from"], name(&sandbox, FROM).as_str());
    assert_eq!(message["text"], "- a list\n[0] codex wrote:[1m");
    let id = message["id"].as_str().unwrap();

    // Reading is only looking, as long as nobody says that it was read.
    let (_, text) = own(&["mail", "read"]);
    assert!(
        text.contains("\n> - a list\n> [0] codex wrote:[1m\n"),
        "{text}"
    );
    assert!(
        text.ends_with(&format!(" with `ork mail ack {id}`.\n")),
        "{text}"
    );
    // The hook comes before the command that marks it, and must not show it once more.
    let ack = command("claude-code", TO, &format!("ork mail ack {id}"));
    assert_eq!(send(&sandbox, "claude-code", &ack), None);
    let read = (Some(0), format!("read: {id}\n"));
    assert_eq!(own(&["mail", "ack", id]), read);
    assert_eq!(own(&["mail", "ack", id]), read);
    assert_eq!(own(&["mail", "read"]).1, "no mail\n");
    for id in ["0", "../mail", ""] {
        let error = format!("error: this session has no message with the id `{id}`\n");
        assert_eq!(own(&["mail", "ack", id]), (Some(1), error));
    }
    assert_eq!(
        send(&sandbox, "claude-code", &prompt("claude-code", TO, "/")),
        None
    );
}

#[test]
fn what_an_agent_in_antigravity_has_read_does_not_come_again() {
    let sandbox = two("antigravity");
    let to = name(&sandbox, TO);
    mail(&sandbox, &[&to, "hello"]);
    let own = |command: &str| {
        let command = agent(&sandbox, "antigravity", TO, &["mail", command]);
        command.run().stdout
    };
    let text = own("read");
    assert!(text.contains("\n> hello\n"), "{text}");
    assert!(!text.contains("mail ack"), "{text}");
    assert_eq!(own("read"), "no mail\n");
    mail(&sandbox, &[&to, "again"]);
    assert!(own("wait").contains("\n> again\n"));
    let next = prompt("antigravity", TO, "/");
    assert_eq!(send(&sandbox, "antigravity", &next), None);
}

#[test]
fn mail_waits_for_a_session_that_is_closed_and_resumed() {
    for harness in ["claude-code", "codex"] {
        let sandbox = two(harness);
        mail(&sandbox, &[&name(&sandbox, TO), "before the end"]);
        let end = event("SessionEnd", TO, Value::Null);
        send(&sandbox, harness, &end);
        let resumed = prompt(harness, TO, "/");
        let text = send(&sandbox, harness, &resumed).unwrap();
        assert!(text.contains("\n> before the end\n"), "{text}");
        assert_eq!(send(&sandbox, harness, &resumed), None);
    }
}

#[test]
fn a_mailbox_that_cannot_be_read_is_not_empty() {
    let sandbox = two("claude-code");
    fs::write(sandbox.ork_home().join("mail"), "").unwrap();
    let run = agent(&sandbox, "claude-code", TO, &["mail", "read"]).run();
    assert_eq!((run.code, run.stdout.as_str()), (Some(1), ""));
    let start = "error: could not open the mailbox: ";
    assert!(run.stderr.starts_with(start), "{}", run.stderr);
}

#[test]
fn waiting_ends_with_a_message_or_when_the_time_is_over() {
    let sandbox = two("claude-code");
    let wait = |seconds: &str| {
        let command = ["mail", "wait", "--for", seconds];
        agent(&sandbox, "claude-code", TO, &command)
    };
    assert_eq!(wait("0").run().stdout, "no mail\n");
    let waiting = wait("9").start();
    sleep(Duration::from_millis(50));
    mail(&sandbox, &[&name(&sandbox, TO), "here it is"]);
    let text = waiting.finish().stdout;
    assert!(text.contains("\n> here it is\n"), "{text}");
}

#[test]
fn a_message_to_the_project_reaches_every_other_session_of_it() {
    let sandbox = Sandbox::new();
    let harness = "antigravity";
    for (id, directory) in [("a", "/"), ("b", "/"), ("c", "/"), ("elsewhere", "/bin")] {
        send(&sandbox, harness, &prompt(harness, id, directory));
    }
    let command = [
        "mail", "send", "project", "I will rename the crate", "--json",
    ];
    // What follows the message belongs to it, so the flag has no effect there.
    let text = agent(&sandbox, harness, "a", &command).run().stdout;
    assert_eq!(text.lines().count(), 2, "{text}");
    agent(&sandbox, harness, "c", &["mail", "send", "project", "wait"]).run();
    let text = |id: &str| send(&sandbox, harness, &prompt(harness, id, "/"));
    for (id, answer) in [("b", "<name>"), ("c", &name(&sandbox, "a"))] {
        let text = text(id).unwrap();
        assert!(
            text.contains("> I will rename the crate --json\n"),
            "{text}"
        );
        let answer = format!("`ork mail send {answer} '...'`");
        assert!(text.contains(&answer), "{text}");
    }
    assert!(text("a").unwrap().contains("> wait\n"));
    assert_eq!(
        send(&sandbox, harness, &prompt(harness, "elsewhere", "/bin")),
        None
    );
}

#[test]
fn a_recipient_can_be_named_by_the_start_of_its_name() {
    let sandbox = two("claude-code");
    let to = name(&sandbox, TO);
    let word = to.split('-').next().unwrap();
    for short in [word.to_owned(), word.to_uppercase()] {
        let run = mail(&sandbox, &["--json", &short, "hello"]);
        let report: Value = serde_json::from_str(&run.stdout).unwrap();
        let id = unread(&sandbox, "claude-code").last().unwrap()["id"].clone();
        let expected = json!({
            "to": to,
            "harness": "claude-code",
            "id": id,
            "outcome": "working",
        });
        assert_eq!(report["sent"], json!([expected]));
    }
    // Neither itself, nor a part of a word, nor nobody.
    let own = name(&sandbox, FROM);
    for name in [&own, &word[..2], "", "project"] {
        let run = agent(&sandbox, "codex", FROM, &["mail", "send", name, "hello"]).run();
        let error =
            format!("error: `{name}` is no other open session; these are:\n  {to} (claude-code)\n");
        assert_eq!((run.code, run.stderr), (Some(1), error));
    }
    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", TO, Value::Null),
    );
    let run = agent(&sandbox, "codex", FROM, &["mail", "send", &to, "hello"]).run();
    let error = format!("error: `{to}` is no other open session, and there is none\n");
    assert_eq!((run.code, run.stderr), (Some(1), error));
}

#[test]
fn a_message_can_come_from_standard_input() {
    let sandbox = two("claude-code");
    let to = name(&sandbox, TO);
    let from_input = |text: &str| {
        let command = agent(&sandbox, "codex", FROM, &["mail", "send", &to, "-"]);
        command.input(text).run()
    };
    assert_eq!(from_input("run `date`\n\nand \"that\"\n").code, Some(0));
    assert_eq!(
        unread(&sandbox, "claude-code")[0]["text"],
        "run `date`\n\nand \"that\""
    );
    for (text, problem) in [
        (" \n".to_owned(), "it is empty"),
        (
            "x".repeat(5999),
            "its reader would get 6001 bytes, and 6000 fit; put it into a file and send the path",
        ),
    ] {
        let error = format!("error: could not send the message: {problem}\n");
        let run = from_input(&text);
        assert_eq!((run.code, run.stderr), (Some(1), error));
    }
}

#[test]
fn only_one_of_many_readers_gets_a_message() {
    let sandbox = two("claude-code");
    let to = name(&sandbox, TO);
    for count in 0..5 {
        mail(&sandbox, &[&to, &format!("message {count}")]);
    }
    let command = command("claude-code", TO, "ls").to_string();
    let hooks = (0..8).map(|_| {
        let hook = sandbox.prepare(&["hook", "claude-code"]);
        hook.input(&command).start()
    });
    let hooks: Vec<_> = hooks.collect();
    let shown: String = hooks.into_iter().map(|hook| hook.finish().stdout).collect();
    for count in 0..5 {
        let message = format!("> message {count}\\n");
        assert_eq!(shown.matches(&message).count(), 1, "{message} in {shown}");
    }
}

#[test]
fn mail_needs_a_session() {
    let sandbox = Sandbox::new();
    for arguments in [&["mail", "read"][..], &["mail", "send", "project", "hello"]] {
        let run = sandbox.ork(arguments);
        assert_eq!((run.code, run.stdout.as_str()), (Some(1), ""));
        assert!(
            run.stderr.contains("the agent of a session"),
            "{}",
            run.stderr
        );
    }
    send(&sandbox, "claude-code", &prompt("claude-code", TO, "/"));
    assert_eq!(session(&sandbox)["id"], TO);
    let run = agent(
        &sandbox,
        "claude-code",
        TO,
        &["mail", "send", "project", "hello"],
    )
    .run();
    let error = "error: `project` is no other open session, and there is none\n";
    assert_eq!((run.code, run.stderr.as_str()), (Some(1), error));
}

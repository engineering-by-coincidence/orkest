//! Mail and pending wakes across /clear.

use std::fs;

use serde_json::{Value, json};

use super::{FROM, TO, mail, two};
use crate::harness::{agent, command, event, name, prompt, send, sessions, stop};

const NEW: &str = "cleared";

#[test]
fn unread_mail_and_mail_sent_during_clear_reach_the_new_session_in_claude_code() {
    let sandbox = two("claude-code");
    let to = name(&sandbox, TO);
    mail(&sandbox, &[&to, "before clear"]);

    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", TO, json!({ "reason": "clear" })),
    );
    // Sent in the moment between SessionEnd and SessionStart, both by name and to the project.
    send(&sandbox, "codex", &prompt("codex", FROM, "/"));
    mail(&sandbox, &[&to, "between by name"]);
    mail(&sandbox, &["project", "between to project"]);

    send(
        &sandbox,
        "claude-code",
        &event("SessionStart", NEW, json!({ "source": "clear" })),
    );
    // A late or duplicate SessionEnd of the old id does no harm.
    for reason in ["clear", "other"] {
        send(
            &sandbox,
            "claude-code",
            &event("SessionEnd", TO, json!({ "reason": reason })),
        );
    }
    assert_eq!(name(&sandbox, NEW), to);

    let text = send(&sandbox, "claude-code", &prompt("claude-code", NEW, "/")).unwrap();
    for line in ["before clear", "between by name", "between to project"] {
        assert!(
            text.contains(&format!("> {line}\n")),
            "{line} missing in {text}"
        );
    }
    assert_eq!(
        send(&sandbox, "claude-code", &prompt("claude-code", NEW, "/")),
        None
    );
}

#[test]
fn unread_mail_and_pending_wakes_move_to_the_new_session_in_codex() {
    let sandbox = two("codex");
    send(&sandbox, "codex", &stop("codex", TO));
    let to = name(&sandbox, TO);
    // There is no `codex` on the PATH yet, so this message waits in `untold` for a hook to wake TO.
    let sent = mail(&sandbox, &[&to, "wake me after clear"]).stdout;
    assert!(sent.contains("Hooks try again"), "{sent}");

    // The user clears TO and sends a prompt in NEW, which stops again before reading everything.
    send(
        &sandbox,
        "codex",
        &event(
            "SessionStart",
            NEW,
            json!({ "source": "clear", "cwd": "/" }),
        ),
    );
    // Before NEW's prompt takes the message, install `codex` and trigger catch_up from FROM's hook:
    // the pending wake in `untold` must now target NEW, not the old id TO.
    let woken = sandbox.path("woken");
    sandbox.script(
        "bin/codex",
        &format!("printf '%s\\n' \"$3\" > '{}'", woken.display()),
    );
    send(&sandbox, "codex", &command("codex", FROM, "ls"));
    assert_eq!(fs::read_to_string(&woken).unwrap().trim(), NEW);

    // Late SessionEnd of TO 60s later leaves NEW and its unread mail intact.
    send(&sandbox, "codex", &event("SessionEnd", TO, Value::Null));
    let text = send(&sandbox, "codex", &prompt("codex", NEW, "/")).unwrap();
    assert!(text.contains("> wake me after clear\n"), "{text}");
    let run = agent(&sandbox, "codex", NEW, &["mail", "read"]).run();
    assert_eq!(run.stdout, "no mail\n");
    assert_eq!(sessions(&sandbox).len(), 2);
    assert_eq!(name(&sandbox, NEW), to);
}

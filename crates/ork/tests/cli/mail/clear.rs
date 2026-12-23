//! Mail and pending wakes across /clear.

use std::fs;

use serde_json::{Value, json};

use super::{FROM, TO, mail, two};
use crate::harness::{agent, command, event, name, prompt, send, sessions, stop};
use crate::support::{Sandbox, wait_until};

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

#[test]
fn a_message_written_to_an_old_session_just_after_clear_moves_to_the_new_one_once() {
    let sandbox = Sandbox::new();
    // `FROM` is in `/`; `early` (idle codex) and `TO` (claude-code) are in `/` too.
    // Loop until we pick an id for `early` whose generated name sorts before `TO`'s name, so that
    // `mail send project` looks up `[early, TO]` first, then wakes `early` BEFORE writing to `TO`.
    send(&sandbox, "codex", &prompt("codex", FROM, "/"));
    send(&sandbox, "claude-code", &prompt("claude-code", TO, "/"));
    let to_name = name(&sandbox, TO);
    let early_id = (0..200)
        .map(|n| format!("early-{n}"))
        .find(|candidate| {
            send(&sandbox, "codex", &prompt("codex", candidate, "/"));
            let early_name = name(&sandbox, candidate);
            if early_name < to_name {
                send(&sandbox, "codex", &stop("codex", candidate));
                true
            } else {
                send(
                    &sandbox,
                    "codex",
                    &event("SessionEnd", candidate, Value::Null),
                );
                false
            }
        })
        .expect("found a session name that sorts before TO");

    // When `mail send project` wakes `early` (after looking up `[early, TO]`), pause `bin/codex`
    // while the test process itself clears `TO` -> `NEW`, then let `mail send project` proceed to
    // write `TO`'s copy into `TO`'s stale mailbox and forward it to `NEW`.
    let (ready, cleared) = (sandbox.path("ready"), sandbox.path("cleared"));
    let ork = env!("CARGO_BIN_EXE_ork");
    let early_turn = prompt("codex", &early_id, "/");
    sandbox.script(
        "bin/codex",
        &format!(
            "if [ \"$3\" = '{early_id}' ]; then\n  \
               echo > '{}'\n  \
               until [ -e '{}' ]; do /bin/sleep 0.01; done\n  \
               echo '{early_turn}' | '{ork}' hook codex > /dev/null\n\
             fi",
            ready.display(),
            cleared.display(),
        ),
    );

    let sending = agent(
        &sandbox,
        "codex",
        FROM,
        &["mail", "send", "project", "written after clear"],
    )
    .start();
    wait_until("early recipient wake", || ready.exists());
    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", TO, json!({ "reason": "clear" })),
    );
    send(
        &sandbox,
        "claude-code",
        &event("SessionStart", NEW, json!({ "source": "clear" })),
    );
    fs::write(&cleared, "").unwrap();

    let sent = sending.finish();
    assert_eq!((sent.code, sent.stderr.as_str()), (Some(0), ""));
    assert_eq!(name(&sandbox, NEW), to_name);

    // `NEW` reads the forwarded message once on its next prompt, and nothing is left behind.
    let delivered = send(&sandbox, "claude-code", &prompt("claude-code", NEW, "/")).unwrap();
    assert_eq!(
        delivered.matches("> written after clear\n").count(),
        1,
        "{delivered}"
    );
    assert_eq!(
        send(&sandbox, "claude-code", &prompt("claude-code", NEW, "/")),
        None
    );
}

#[test]
fn direct_mail_sent_across_repeated_clears_is_never_lost() {
    let sandbox = two("claude-code");
    let to_name = name(&sandbox, TO);
    let mut current_id = TO.to_owned();
    let mut delivered_all = String::new();

    for round in 0..6 {
        let next_id = format!("cleared-{round}");
        let msg = format!("round-message-{round}");
        let sending = agent(
            &sandbox,
            "codex",
            FROM,
            &["mail", "send", "--to", &to_name, &msg],
        )
        .start();
        send(
            &sandbox,
            "claude-code",
            &event("SessionEnd", &current_id, json!({ "reason": "clear" })),
        );
        send(
            &sandbox,
            "claude-code",
            &event("SessionStart", &next_id, json!({ "source": "clear" })),
        );
        let run = sending.finish();
        assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""), "{round}");
        current_id = next_id;
        if let Some(text) = send(
            &sandbox,
            "claude-code",
            &prompt("claude-code", &current_id, "/"),
        ) {
            delivered_all.push_str(&text);
        }
    }
    for round in 0..6 {
        let expected = format!("> round-message-{round}\n");
        assert_eq!(
            delivered_all.matches(&expected).count(),
            1,
            "{expected} in {delivered_all}"
        );
    }
}

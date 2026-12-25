//! Mail and pending wakes across /clear.

use std::fs;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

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
    let stand_in = sandbox.script(
        "bin/codex",
        &format!(
            "[ -n \"$3\" ] || exit 0\nprintf '%s\\n' \"$3\" > '{}'",
            woken.display()
        ),
    );
    let _ = Command::new(&stand_in).status().unwrap();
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
    let stand_in = sandbox.script(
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
    let _ = Command::new(&stand_in).status().unwrap();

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

fn early_before(sandbox: &Sandbox, directory: &str, to_name: &str) -> String {
    (0..200)
        .map(|n| format!("early-{n}"))
        .find(|candidate| {
            send(sandbox, "codex", &prompt("codex", candidate, directory));
            let early_name = name(sandbox, candidate);
            if early_name.as_str() < to_name {
                send(
                    sandbox,
                    "codex",
                    &event("Stop", candidate, json!({ "cwd": directory })),
                );
                true
            } else {
                send(
                    sandbox,
                    "codex",
                    &event("SessionEnd", candidate, Value::Null),
                );
                false
            }
        })
        .expect("found a session name that sorts before TO")
}

#[test]
fn renumbering_during_clear_updates_the_wake_notice_marker_and_receipt() {
    let sandbox = Sandbox::new();
    let (main, _) = sandbox.repository();
    let sub = main.join("src");
    let (main_dir, sub_dir) = (main.to_str().unwrap(), sub.to_str().unwrap());
    send(&sandbox, "codex", &prompt("codex", FROM, sub_dir));
    send(&sandbox, "codex", &prompt("codex", TO, main_dir));
    send(
        &sandbox,
        "codex",
        &event("Stop", TO, json!({ "cwd": main_dir })),
    );
    let to_name = name(&sandbox, TO);
    let early_id = early_before(&sandbox, sub_dir, &to_name);

    let (ready, cleared, wake_note) = (
        sandbox.path("ready"),
        sandbox.path("cleared"),
        sandbox.path("wake-note"),
    );
    let ork = env!("CARGO_BIN_EXE_ork");
    let early_turn = prompt("codex", &early_id, sub_dir);
    let stand_in = sandbox.script(
        "bin/codex",
        &format!(
            "[ -n \"$3\" ] || exit 0\n\
             if [ \"$3\" = '{early_id}' ]; then\n  \
               echo > '{}'\n  \
               until [ -e '{}' ]; do /bin/sleep 0.01; done\n  \
               echo '{early_turn}' | '{ork}' hook codex > /dev/null\n\
             else\n  \
               printf '%s' \"$5\" > '{}'\n  \
               exit 1\n\
             fi",
            ready.display(),
            cleared.display(),
            wake_note.display(),
        ),
    );
    let _ = Command::new(&stand_in).status().unwrap();

    // Whatever number the message gets, `NEW` has already read one with it.
    let new_key = ork_sessions::key("codex", NEW);
    let expected_id = occupy_read_numbers(&sandbox, &new_key, 5_000);
    let sending = agent(
        &sandbox,
        "codex",
        FROM,
        &[
            "mail", "send", "--json", "project", "renumbered across clear",
        ],
    )
    .start();
    wait_until("early wake", || ready.exists());
    send(
        &sandbox,
        "codex",
        &event(
            "SessionStart",
            NEW,
            json!({ "source": "clear", "cwd": main }),
        ),
    );

    fs::write(&cleared, "").unwrap();

    let sent = sending.finish();
    assert_eq!((sent.code, sent.stderr.as_str()), (Some(0), ""));
    let report: Value = serde_json::from_str(&sent.stdout).unwrap();
    let receipt = report["sent"]
        .as_array()
        .unwrap()
        .iter()
        .find(|it| it["to"] == to_name)
        .unwrap();
    assert_eq!(receipt["id"], expected_id);
    let note = fs::read_to_string(&wake_note).unwrap();
    assert!(note.contains(&format!("message {expected_id}")), "{note}");
    assert!(
        sandbox
            .ork_home()
            .join("mail/untold")
            .join(format!("{new_key}.{expected_id}"))
            .exists()
    );
}

/// Takes the numbers of the next messages. The sender waits only a few seconds for a recipient to wake
/// up, so this has to be done before it starts: it takes numbers from the time when it will be done.
fn occupy_read_numbers(sandbox: &Sandbox, mailbox: &str, span_ms: u64) -> String {
    let read_dir = sandbox.ork_home().join("mail").join(mailbox).join("read");
    fs::create_dir_all(&read_dir).expect("read directory can be created");
    let seed = sandbox.path("read-seed.json");
    fs::write(&seed, "{}").expect("seed file can be written");
    let now_ms = || {
        let elapsed = SystemTime::now().duration_since(UNIX_EPOCH);
        let elapsed = elapsed.expect("clock is after 1970").as_millis();
        u64::try_from(elapsed).expect("milliseconds fit in u64")
    };
    let start = now_ms() + span_ms;
    for number in start..=start + span_ms {
        fs::hard_link(&seed, read_dir.join(format!("{number:x}.json")))
            .expect("dummy read entry can be linked");
    }
    wait_until("the first of these numbers", || now_ms() >= start);
    format!("{:x}", start + span_ms + 1)
}

#[test]
fn a_recipient_that_ends_during_delivery_reports_ended_in_json_and_text_and_waits_for_resume() {
    for as_json in [true, false] {
        let sandbox = Sandbox::new();
        send(&sandbox, "codex", &prompt("codex", FROM, "/"));
        send(&sandbox, "claude-code", &prompt("claude-code", TO, "/"));
        let to_name = name(&sandbox, TO);
        let early_id = early_before(&sandbox, "/", &to_name);

        let (ready, ended_flag) = (sandbox.path("ready"), sandbox.path("ended"));
        let ork = env!("CARGO_BIN_EXE_ork");
        let early_turn = prompt("codex", &early_id, "/");
        let stand_in = sandbox.script(
            "bin/codex",
            &format!(
                "if [ \"$3\" = '{early_id}' ]; then\n  \
                   echo > '{}'\n  \
                   until [ -e '{}' ]; do /bin/sleep 0.01; done\n  \
                   echo '{early_turn}' | '{ork}' hook codex > /dev/null\n\
                 fi",
                ready.display(),
                ended_flag.display(),
            ),
        );
        let _ = Command::new(&stand_in).status().unwrap();

        let args: &[&str] = if as_json {
            &["mail", "send", "--json", "project", "while ending"]
        } else {
            &["mail", "send", "project", "while ending"]
        };
        let sending = agent(&sandbox, "codex", FROM, args).start();
        wait_until("early wake", || ready.exists());
        send(
            &sandbox,
            "claude-code",
            &event("SessionEnd", TO, json!({ "reason": "other" })),
        );
        fs::write(&ended_flag, "").unwrap();

        let sent = sending.finish();
        assert_eq!((sent.code, sent.stderr.as_str()), (Some(0), ""));
        if as_json {
            let report: Value = serde_json::from_str(&sent.stdout).unwrap();
            let receipt = report["sent"]
                .as_array()
                .unwrap()
                .iter()
                .find(|it| it["to"] == to_name)
                .unwrap();
            assert_eq!(receipt["outcome"], "ended");
            assert_eq!(receipt.get("reason"), None);
        } else {
            let expected =
                format!("{to_name} has ended; the message waits in case the session is resumed");
            assert!(sent.stdout.contains(&expected), "{}", sent.stdout);
            assert!(!sent.stdout.contains("next prompt"), "{}", sent.stdout);
        }
        let resumed = send(&sandbox, "claude-code", &prompt("claude-code", TO, "/")).unwrap();
        assert!(resumed.contains("> while ending\n"), "{resumed}");
    }
}

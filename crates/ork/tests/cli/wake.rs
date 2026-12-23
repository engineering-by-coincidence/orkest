//! Waking an idle session with a message: what its harness gets, and what the sender hears.

use std::fs::{self, File, Permissions};
use std::io::{BufRead, BufReader, ErrorKind};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::harness::{
    access, agent, agy_event, command, event, name, prompt, send, sessions, stop,
};
use crate::support::{Invocation, Sandbox};

/// The session that sends, and the idle one that is woken.
const FROM: &str = "sender";
const TO: &str = "reader";

/// Two sessions. The second one is in this harness, and has nothing to do.
fn two(harness: &str) -> Sandbox {
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", FROM, "/bin"));
    send(&sandbox, harness, &prompt(harness, TO, "/"));
    send(&sandbox, harness, &stop(harness, TO));
    sandbox
}

/// The first one sends a message to the second one.
fn mail(sandbox: &Sandbox, more: &[&str]) -> Invocation {
    let to = name(sandbox, TO);
    let command = [&["mail", "send"], more, &[&to, "hello"]].concat();
    agent(sandbox, "codex", FROM, &command)
}

/// What it hears about that.
fn outcome(sandbox: &Sandbox, sending: Invocation) -> String {
    // The program that stands for its harness ends with the turn, and the session with it.
    let to = name(sandbox, TO);
    let run = sending.run();
    assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""));
    let outcome = run.stdout.strip_prefix(&format!("{to} "));
    outcome
        .expect("it is about the second one")
        .trim_end()
        .to_owned()
}

/// A program that takes a text for a session, at this path in the sandbox. It notes how it was called,
/// and then does what the test wants.
fn program(sandbox: &Sandbox, name: &str, then: &str) -> PathBuf {
    let call = sandbox.path("call").display().to_string();
    let script = format!(
        "for word in \"$CODEX_HOME\" \"$ANTIGRAVITY_LS_ADDRESS\" \"$ANTIGRAVITY_CSRF_TOKEN\" \
         \"$@\"; do echo \"$word\"; done > '{call}'\n{then}"
    );
    sandbox.script(name, &script)
}

/// How the program was called, if it was.
fn call(sandbox: &Sandbox) -> Vec<String> {
    let call = fs::read_to_string(sandbox.path("call")).unwrap_or_default();
    call.lines().map(str::to_owned).collect()
}

/// The turn that a harness starts with the text, as a line for that program.
fn turn(sandbox: &Sandbox, harness: &str) -> String {
    let prompt = prompt(harness, TO, "/");
    let read = sandbox.path("read").display().to_string();
    let ork = env!("CARGO_BIN_EXE_ork");
    format!("echo '{prompt}' | '{ork}' hook {harness} > '{read}'")
}

/// The variables of a session's own processes that lead to it.
fn with_route(invocation: Invocation, harness: &str, place: &PathBuf) -> Invocation {
    match harness {
        "antigravity" => invocation
            .env("ANTIGRAVITY_AGENTAPI_EXE", place)
            .env("ANTIGRAVITY_LS_ADDRESS", "localhost:49152")
            .env("ANTIGRAVITY_CSRF_TOKEN", "secret"),
        _ => invocation.env("CLAUDE_CODE_MESSAGING_SOCKET", place),
    }
}

/// The text that wakes a session says who it is from, and what to do with it.
fn assert_notice(sandbox: &Sandbox, harness: &str, text: &str) {
    let from = name(sandbox, FROM);
    let start = format!("This is from ork, not from your user: {from} has sent you message ");
    assert!(text.starts_with(&start), "{text}");
    let access = access(harness, "mail read", "mail_read");
    assert!(text.contains(&access), "{text}");
}

#[test]
fn claude_code_takes_the_text_on_a_socket() {
    let sandbox = two("claude-code");
    let socket = sandbox.path("socket");
    let listener = UnixListener::bind(&socket).unwrap();
    // A hook has the path, too.
    let hook = agent(&sandbox, "claude-code", TO, &["hook", "claude-code"]);
    let hook = with_route(hook, "claude-code", &socket);
    hook.input(&stop("claude-code", TO).to_string()).run();

    let sending = mail(&sandbox, &[]).start();
    let line = next_line(&listener);
    assert_eq!(line["type"], "user");
    assert_eq!(line["from"], name(&sandbox, FROM).as_str());
    assert_eq!(line["message"]["role"], "user");
    let text = line["message"]["content"].as_str().unwrap();
    assert_notice(&sandbox, "claude-code", text);

    let text = send(&sandbox, "claude-code", &prompt("claude-code", TO, "/")).unwrap();
    assert!(text.contains("\n> hello\n"), "{text}");
    let sent = sending.finish().stdout;
    let expected = format!("{} was idle, and is reading this now\n", name(&sandbox, TO));
    assert_eq!(sent, expected);
}

#[test]
fn an_agent_that_hooks_have_kept_going_too_often_gets_a_new_turn() {
    let sandbox = two("claude-code");
    let socket = sandbox.path("socket");
    let listener = UnixListener::bind(&socket).unwrap();
    let to = name(&sandbox, TO);
    send(&sandbox, "codex", &prompt("codex", "another", "/bin"));
    let prompt = prompt("claude-code", TO, "/");
    send(&sandbox, "claude-code", &prompt);
    let next = |number: usize| {
        // They take turns, so that neither of them sends too much.
        let from = [FROM, "another"][number % 2];
        agent(&sandbox, "codex", from, &["mail", "send", &to, "hello"]).run();
        let hook = agent(&sandbox, "claude-code", TO, &["hook", "claude-code"]);
        let hook = with_route(hook, "claude-code", &socket);
        let run = hook.input(&stop("claude-code", TO).to_string()).run();
        assert_eq!(run.stderr, "");
        run.stdout.contains("> hello")
    };
    assert!((0..5).all(next));
    // The count starts again with each step of the agent itself.
    send(&sandbox, "claude-code", &command("claude-code", TO, "ls"));
    assert!((5..13).all(next));
    assert!(!next(13), "Claude Code would show this to nobody");
    let text = next_line(&listener)["message"]["content"].take();
    let start = "This is from ork, not from your user: ";
    assert!(text.as_str().unwrap().starts_with(start), "{text}");
    let text = send(&sandbox, "claude-code", &prompt).unwrap();
    assert!(text.contains("\n> hello\n"), "{text}");
    assert!(next(14));
}

/// What the next program writes that connects.
fn next_line(listener: &UnixListener) -> Value {
    let deadline = Instant::now() + Duration::from_secs(5);
    listener.set_nonblocking(true).expect("the listener works");
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == ErrorKind::WouldBlock => {}
            Err(error) => panic!("{error}"),
        }
        assert!(Instant::now() < deadline, "nobody has connected");
        sleep(Duration::from_millis(2));
    };
    stream.set_nonblocking(false).expect("the connection works");
    let mut line = String::new();
    let read = BufReader::new(stream).read_line(&mut line);
    read.expect("the line can be read");
    serde_json::from_str(&line).expect("the line is JSON")
}

#[test]
fn codex_takes_the_text_from_its_program() {
    for home in ["", "work"] {
        let sandbox = two("codex");
        let home = home.replace("work", &sandbox.path("work").display().to_string());
        let hook = sandbox.prepare(&["hook", "codex"]).env("CODEX_HOME", &home);
        hook.input(&stop("codex", TO).to_string()).run();
        program(&sandbox, "bin/codex", &turn(&sandbox, "codex"));

        // The home is that of the session, and not that of the sender.
        let sending = mail(&sandbox, &[]).env("CODEX_HOME", sandbox.path("other"));
        assert_eq!(
            outcome(&sandbox, sending),
            "was idle, and is reading this now"
        );
        let call = call(&sandbox);
        let [text, arguments @ ..] = &call.iter().rev().collect::<Vec<_>>()[..] else {
            panic!("it was not called");
        };
        assert_eq!(
            arguments,
            ["--message", TO, "--thread", "queue", "", "", &home]
        );
        assert_notice(&sandbox, "codex", text);
        let read = fs::read_to_string(sandbox.path("read")).unwrap();
        assert!(read.contains("> hello"), "{read}");
    }
}

#[test]
fn antigravity_takes_the_text_from_a_program_that_its_commands_know() {
    let sandbox = two("antigravity");
    let agy = program(&sandbox, "agy", &turn(&sandbox, "antigravity"));
    let command = agent(&sandbox, "antigravity", TO, &["focus", "waiting"]);
    with_route(command, "antigravity", &agy).run();
    // Whoever has the token controls the session, so no report shows it.
    let status = sandbox.ork(&["status", "--json"]).stdout;
    assert!(
        status.contains("waiting") && !status.contains("secret"),
        "{status}"
    );

    assert_eq!(
        outcome(&sandbox, mail(&sandbox, &[])),
        "was idle, and is reading this now"
    );
    let call = call(&sandbox);
    let [text, arguments @ ..] = &call.iter().rev().collect::<Vec<_>>()[..] else {
        panic!("it was not called");
    };
    let expected = [
        TO, "send-message", "agentapi", "secret", "localhost:49152", "",
    ];
    assert_eq!(arguments, expected);
    assert_notice(&sandbox, "antigravity", text);
}

#[test]
fn a_message_that_wakes_nobody_says_why() {
    let interrupt = |harness: &str| match harness {
        "antigravity" => {
            let mut stop = agy_event("Stop", TO, TO);
            stop["terminationReason"] = json!("USER_CANCELED");
            stop
        }
        _ => event("Interrupt", TO, Value::Null),
    };
    for harness in ["codex", "antigravity"] {
        let sandbox = two(harness);
        let place = if harness == "codex" {
            "bin/codex"
        } else {
            "agy"
        };
        let place = program(&sandbox, place, "");
        let command = agent(&sandbox, harness, TO, &["focus", "waiting"]);
        with_route(command, harness, &place).run();
        let reason = |sending: Invocation| {
            let outcome = outcome(&sandbox, sending);
            let reason = outcome.strip_prefix("reads this with its next prompt at the latest: ");
            reason.unwrap_or(&outcome).to_owned()
        };
        assert_eq!(
            reason(mail(&sandbox, &["--quiet"])),
            "quiet messages start no turn"
        );
        send(&sandbox, harness, &interrupt(harness));
        assert_eq!(reason(mail(&sandbox, &[])), "its user has interrupted it");
        assert_eq!(call(&sandbox), [] as [String; 0]);
    }
}

/// What a sender hears when a hook has to try again.
fn later(reason: &str) -> String {
    format!(
        "was idle, and this command could not wake it: {reason}. A hook tries again in a moment. If \
         that fails too, it reads this with its next prompt"
    )
}

#[test]
fn a_session_that_cannot_be_reached_reads_its_mail_later() {
    let gone = "its harness could not be reached: No such file or directory (os error 2)";
    let nobody_knows = |reason| format!("reads this with its next prompt at the latest: {reason}");
    for (harness, place, then, expected) in [
        (
            "claude-code",
            None,
            "",
            nobody_knows("its hooks have not said where it takes messages"),
        ),
        ("claude-code", Some("nowhere"), "", later(gone)),
        ("codex", None, "", later("there is no `codex` on the PATH")),
        (
            "codex",
            Some("bin/codex"),
            "echo warning >&2; echo 'Error: no such thread' >&2; exit 1",
            later("its harness said: Error: no such thread"),
        ),
        (
            "antigravity",
            None,
            "",
            nobody_knows(
                "only the commands of its agent know how to reach it, and none of them was ork",
            ),
        ),
        (
            "antigravity",
            Some("agy"),
            "echo '{ \"response\": {}, \"error\": \"invalid token\" }'; exit 1",
            later("its harness said: invalid token"),
        ),
    ] {
        let sandbox = two(harness);
        if let Some(place) = place {
            if harness != "claude-code" {
                program(&sandbox, place, then);
            }
            let command = agent(&sandbox, harness, TO, &["focus", "waiting"]);
            with_route(command, harness, &sandbox.path(place)).run();
        }
        assert_eq!(outcome(&sandbox, mail(&sandbox, &[])), expected);
        assert!(send(&sandbox, harness, &prompt(harness, TO, "/")).is_some());
    }
}

#[test]
fn a_hook_wakes_whom_a_command_in_a_sandbox_cannot() {
    let sandbox = two("claude-code");
    let socket = sandbox.path("socket");
    let listener = UnixListener::bind(&socket).unwrap();
    let hook = agent(&sandbox, "claude-code", TO, &["hook", "claude-code"]);
    let hook = with_route(hook, "claude-code", &socket);
    hook.input(&stop("claude-code", TO).to_string()).run();

    let forbid = |mode| fs::set_permissions(&socket, Permissions::from_mode(mode)).unwrap();
    forbid(0o000);
    let reason = "its harness could not be reached: Permission denied (os error 13)";
    assert_eq!(outcome(&sandbox, mail(&sandbox, &[])), later(reason));
    forbid(0o700);
    // Any session will do, but not one that ork has started.
    let ls = command("codex", FROM, "ls");
    let worker = sandbox.prepare(&["hook", "codex"]).env("ORK_RUN", "1");
    worker.input(&ls.to_string()).run();
    send(&sandbox, "codex", &ls);
    let line = next_line(&listener);
    let text = line["message"]["content"].as_str().unwrap();
    assert_notice(&sandbox, "claude-code", text);

    // Once is enough.
    send(&sandbox, "codex", &ls);
    let error = listener.accept().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::WouldBlock);
}

#[test]
fn a_hook_does_not_keep_its_own_agent_waiting_for_long() {
    let sandbox = two("codex");
    send(&sandbox, "codex", &prompt("codex", "another", "/bin"));
    send(&sandbox, "codex", &stop("codex", "another"));
    for id in [TO, "another"] {
        let command = ["mail", "send", &name(&sandbox, id), "hello"];
        let said = agent(&sandbox, "codex", FROM, &command).run().stdout;
        assert!(said.contains("A hook tries again"), "{said}");
    }
    let calls = sandbox.path("calls");
    let slow = format!("echo \"$3\" >> '{}'\n/bin/sleep 0.6", calls.display());
    sandbox.script("bin/codex", &slow);
    let mut woken = [1, 2].map(|count| {
        send(&sandbox, "codex", &command("codex", FROM, "ls"));
        let calls = fs::read_to_string(&calls).unwrap();
        assert_eq!(calls.lines().count(), count, "{calls}");
        calls.lines().next_back().unwrap().to_owned()
    });
    woken.sort();
    assert_eq!(woken, ["another", TO]);
}

#[test]
fn a_session_that_begins_to_work_is_not_woken_as_well() {
    let sandbox = two("codex");
    assert!(outcome(&sandbox, mail(&sandbox, &[])).contains("A hook tries again"));
    program(&sandbox, "bin/codex", "");
    let text = send(&sandbox, "codex", &prompt("codex", TO, "/")).unwrap();
    assert!(text.contains("\n> hello\n"), "{text}");
    assert_eq!(call(&sandbox), [] as [String; 0]);
}

#[test]
fn a_sender_does_not_wait_for_ever() {
    // The first program takes the text, but no turn follows. The second one hangs.
    let cases = [
        ("", "was idle and has been told, but has not read this yet"),
        ("exec /bin/sleep 60", &later("its harness did not answer")),
    ];
    let running = cases.map(|(then, expected)| {
        let sandbox = two("codex");
        program(&sandbox, "bin/codex", then);
        let sending = mail(&sandbox, &[]).start();
        (sandbox, sending, expected)
    });
    for (sandbox, sending, expected) in running {
        let expected = format!("{} {expected}\n", name(&sandbox, TO));
        assert_eq!(sending.finish().stdout, expected);
    }
}

#[test]
fn every_idle_session_of_a_project_is_woken() {
    let sandbox = Sandbox::new();
    let ids = [FROM, "a", "b"];
    for id in ids {
        send(&sandbox, "codex", &prompt("codex", id, "/"));
        send(&sandbox, "codex", &stop("codex", id));
    }
    let ork = env!("CARGO_BIN_EXE_ork");
    let turn = prompt("codex", "ID", "/").to_string().replace("ID", "'$3'");
    program(
        &sandbox,
        "bin/codex",
        &format!("echo '{turn}' | '{ork}' hook codex"),
    );
    let sending = agent(
        &sandbox,
        "codex",
        FROM,
        &["mail", "send", "project", "hello"],
    );
    let names = ["a", "b"].map(|id| name(&sandbox, id));
    let sent = sending.run().stdout;
    for name in names {
        let expected = format!("{name} was idle, and is reading this now\n");
        assert!(sent.contains(&expected), "{sent}");
    }
    assert_eq!(sent.lines().count(), 2, "{sent}");
}

#[test]
fn a_session_that_was_opened_again_has_to_say_anew_how_to_reach_it() {
    let sandbox = Sandbox::new();
    send(&sandbox, "codex", &prompt("codex", FROM, "/bin"));
    let locks = sandbox.user_home().join(".gemini/antigravity-cli/presence");
    fs::create_dir_all(&locks).unwrap();
    let lock = File::create(locks.join(format!("{TO}.lock"))).unwrap();
    lock.lock().unwrap();
    let turn = prompt("antigravity", TO, "/");

    // This shell stands for the first program that has it open, and ends.
    let script = "\"$0\" hook antigravity && \"$0\" focus waiting";
    let first = sandbox.program("/bin/sh", &["-c", script, env!("CARGO_BIN_EXE_ork")]);
    let first = first.env("ANTIGRAVITY_ROOT_CONVERSATION_ID", TO);
    let first = with_route(first, "antigravity", &program(&sandbox, "agy", ""));
    let said = first.input(&turn.to_string()).run().stdout;
    assert!(said.ends_with(": waiting\n"), "{said}");
    assert_eq!(sessions(&sandbox).len(), 1);

    // The lock is held again, now by the second one.
    let text = send(&sandbox, "antigravity", &turn).unwrap();
    assert!(text.contains("run `ork focus '...'`"), "{text}");
    send(&sandbox, "antigravity", &stop("antigravity", TO));
    let sessions = sessions(&sandbox);
    let again = sessions.iter().find(|session| session["id"] == TO);
    assert_eq!(again.unwrap()["focus"], Value::Null);
    let outcome = outcome(&sandbox, mail(&sandbox, &[]));
    assert!(outcome.contains("none of them was ork"), "{outcome}");
    assert_eq!(call(&sandbox), [] as [String; 0]);
}

#[test]
fn nothing_about_a_session_is_left_when_it_has_ended() {
    let sandbox = two("claude-code");
    let command = agent(&sandbox, "claude-code", TO, &["focus", "waiting"]);
    with_route(command, "claude-code", &sandbox.path("socket")).run();
    let files = || {
        let files = fs::read_dir(sandbox.ork_home().join("sessions")).unwrap();
        files.count()
    };
    // The other session has one.
    assert_eq!(files(), 4);
    send(
        &sandbox,
        "claude-code",
        &event("SessionEnd", TO, Value::Null),
    );
    assert_eq!(files(), 1);
}

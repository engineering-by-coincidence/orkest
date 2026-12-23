//! Hooks that wake a session which the command of the sender could not reach.

use std::fs::{self, Permissions};
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::{FROM, TO, assert_notice, later, mail, next_line, outcome, two, with_route};
use crate::harness::{agent, command, name, prompt, send, stop};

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
fn hooks_try_for_a_minute_to_wake_a_session() {
    let sandbox = two("codex");
    outcome(&sandbox, mail(&sandbox, &[]));
    let calls = sandbox.path("calls");
    let codex = |result: u8| {
        let script = format!("echo >> '{}'\nexit {result}", calls.display());
        sandbox.script("bin/codex", &script);
    };
    let calls_after_a_hook = || {
        send(&sandbox, "codex", &command("codex", FROM, "ls"));
        fs::read_to_string(&calls).unwrap().lines().count()
    };
    codex(1);
    assert_eq!([(); 2].map(|()| calls_after_a_hook()), [1, 2]);
    codex(0);
    assert_eq!([(); 2].map(|()| calls_after_a_hook()), [3, 3]);

    fs::remove_file(sandbox.path("bin/codex")).unwrap();
    outcome(&sandbox, mail(&sandbox, &[]));
    // The message looks older than it is.
    let mailboxes = fs::read_dir(sandbox.ork_home().join("mail")).unwrap();
    let files = mailboxes.flat_map(|mailbox| fs::read_dir(mailbox.unwrap().path()).unwrap());
    let is_message = |path: &PathBuf| path.extension().is_some_and(|it| it == "json");
    for path in files.map(|file| file.unwrap().path()).filter(is_message) {
        let mut message: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        message["sent"] = json!(message["sent"].as_u64().unwrap() - 60);
        fs::write(path, message.to_string()).unwrap();
    }
    codex(1);
    assert_eq!([(); 2].map(|()| calls_after_a_hook()), [4, 4]);
}

#[test]
fn a_hook_does_not_keep_its_own_agent_waiting_for_long() {
    let sandbox = two("codex");
    send(&sandbox, "codex", &prompt("codex", "another", "/bin"));
    send(&sandbox, "codex", &stop("codex", "another"));
    for id in [TO, "another"] {
        let command = ["mail", "send", &name(&sandbox, id), "hello"];
        let said = agent(&sandbox, "codex", FROM, &command).run().stdout;
        assert!(said.contains("Hooks try again"), "{said}");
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

//! Refusals for local-only commands, workers, spoofed `--asked-by`, and SSH exit codes.

use std::fs;

use serde_json::Value;

use super::{HOST, Pair, install_ssh};
use crate::support::wait_until;
use crate::worker::{WORKERS, print};

#[test]
fn local_only_commands_are_refused_with_a_sentence_before_ssh() {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);

    for args in [
        &["--on", HOST, "focus", "reading"][..],
        &["--on", HOST, "gate", "--", "cargo", "test"],
        &["--on", HOST, "hook", "codex"],
        &["--on", HOST, "mcp", "codex"],
        &["--on", HOST, "paths"],
        &["--on", HOST, "setup", "--check"],
        &["--on", HOST, "mail", "read"],
        &["--on", HOST, "mail", "wait", "--for", "0"],
        &["--on", HOST, "mail", "ack", "1"],
    ] {
        let run = pair.sandbox.ork(args);
        assert_eq!(
            (run.code, run.stderr.as_str()),
            (Some(1), "error: this command works only on this machine\n"),
            "{args:?}"
        );
    }
    assert!(!pair.ssh_was_called());
}

#[test]
fn workers_and_spoofed_or_invalid_origin_flags_are_refused() {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);

    for args in [
        &[
            "--on", HOST, "run", "--harness", "codex", "--model", "m-1", "Go.",
        ][..],
        &[
            "--on", HOST, "consult", "--harness", "codex", "--model", "m-1", "Why?",
        ],
        &["--on", HOST, "run", "steer", "1", "Stop."],
    ] {
        let run = pair.sandbox.prepare(args).env("ORK_RUN", "1").run();
        assert_eq!(run.code, Some(1), "{args:?}");
        assert!(run.stderr.contains("you work for another agent"));
    }
    for args in [
        &["--on", HOST, "mail", "send", "someone", "hi"][..],
        &["mail", "send", "someone@builder", "hi"],
    ] {
        let run = pair.sandbox.prepare(args).env("ORK_RUN", "1").run();
        assert_eq!(run.code, Some(1), "{args:?}");
        assert!(
            run.stderr
                .contains("only the agent of a session can do this")
        );
    }
    assert!(!pair.ssh_was_called());

    for (var, val) in [
        ("CODEX_SESSION_ID", "s-1"),
        ("CLAUDE_CODE_SESSION_ID", "s-2"),
        ("ORK_RUN", "1"),
    ] {
        let spoof = pair
            .sandbox
            .prepare(&[
                "--asked-as", "here", "--asked-by", "other-01@laptop", "mail", "send", "x", "hi",
            ])
            .env(var, val)
            .run();
        assert_eq!(spoof.code, Some(1), "{var}");
        let reason = "error: a session cannot say that it asks from another machine\n";
        assert_eq!(spoof.stderr, reason, "{var}");
    }

    for bad_caller in [
        "Upper@box", "nobox", "@box", "ok@-bad", "ok@a@b", "bad name@box",
    ] {
        let run = pair
            .sandbox
            .ork(&["--asked-as", "here", "--asked-by", bad_caller, "status"]);
        assert_eq!(run.code, Some(1), "{bad_caller}");
    }
    for bad_host in ["", "-bad", "user@box", "a/b"] {
        let run = pair
            .sandbox
            .ork(&[&format!("--asked-as={bad_host}"), "status"]);
        assert_eq!(run.code, Some(1), "{bad_host}");
    }
}

#[test]
fn missing_ssh_and_remote_127_are_reported() {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);

    fs::remove_file(pair.sandbox.path("bin/ssh")).unwrap();
    for args in [
        &["--on", HOST, "status"][..],
        &["mail", "send", "to@builder", "hi"],
    ] {
        let run = pair.sandbox.ork(args);
        assert_eq!(
            (run.code, run.stderr.as_str()),
            (
                Some(1),
                "error: not on your PATH: ssh\n\
                 If that is not so outside of a sandbox, run this command there.\n"
            )
        );
    }

    install_ssh(&pair.sandbox.path("bin/ssh"), &pair.remote_home, None, None);
    fs::remove_file(pair.remote_home.join(".local/bin/ork")).unwrap();
    for args in [
        &["--on", HOST, "status"][..],
        &["mail", "send", "to@builder", "hi"],
    ] {
        let run = pair.sandbox.ork(args);
        assert_eq!(run.code, Some(1));
        assert!(
            run.stderr.ends_with(
                "error: builder has no `ork` in ~/.local/bin or on the PATH of a login shell\n"
            ),
            "{}",
            run.stderr
        );
    }
}

#[test]
fn exit_255_passes_on_ssh_stderr_and_explains_running_tasks() {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);
    pair.sandbox.script(
        "bin/ssh",
        "echo 'ssh: connect to host builder port 22: Connection refused' >&2\nexit 255",
    );

    for args in [
        &["--on", HOST, "status"][..],
        &["mail", "send", "to@builder", "hi"],
    ] {
        let res = pair.sandbox.ork(args);
        assert_eq!(res.code, Some(1), "{args:?}");
        assert!(res.stderr.contains("Connection refused"), "{}", res.stderr);
        assert!(res.stderr.contains("no connection to builder"));
        assert!(res.stderr.contains("known host key"));
        assert!(res.stderr.contains("a key that asks for nothing"));
        assert!(res.stderr.contains("outside of a sandbox"));
        assert!(!res.stderr.contains("goes on there"), "{}", res.stderr);
    }

    let big = "x".repeat(300_000);
    for cmd in ["run", "consult"] {
        let task = [
            "--on", HOST, cmd, "--harness", "codex", "--model", "m-1", "-",
        ];
        let run = pair.sandbox.prepare(&task).input(&big).run();
        assert_eq!(run.code, Some(1), "{cmd}");
        assert!(run.stderr.contains("Connection refused"));
        assert!(
            run.stderr
                .contains("if this had begun, it goes on there: ork --on builder status\n"),
            "{}",
            run.stderr
        );
        assert!(!run.stderr.to_lowercase().contains("broken pipe"));
    }
}

#[test]
fn another_version_there_is_named_as_the_reason() {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);
    fs::remove_file(pair.remote_home.join(".local/bin/ork")).unwrap();
    pair.remote_script(
        "ork",
        "echo \"error: unexpected argument '$1' found\" >&2; exit 2",
    );
    let reason = "error: the `ork` on builder is another version; both machines need the same\n";
    for args in [
        &["--on", HOST, "status", "--json"][..],
        &["--on", HOST, "mail", "send", "to", "hi"],
    ] {
        let run = pair.sandbox.ork(args);
        assert_eq!(run.code, Some(1));
        let expected = format!("error: unexpected argument '--json' found\n{reason}");
        assert_eq!(run.stderr, expected, "{args:?}");
    }
}

#[test]
fn a_login_shell_there_sets_its_own_variables() {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);
    // Such a setting of Claude Code looks as if a session had set it.
    let profile = "export CLAUDE_CODE_MAX_OUTPUT_TOKENS=1 PATH=\"$HOME/tools:$PATH\"\n";
    fs::write(pair.remote_home.join(".profile"), profile).unwrap();
    let tools = pair.remote_home.join("tools");
    fs::create_dir_all(&tools).unwrap();
    pair.remote_script("codex", &print(WORKERS[1].2));
    fs::rename(
        pair.remote_home.join(".local/bin/codex"),
        tools.join("codex"),
    )
    .unwrap();
    fs::create_dir_all(pair.sandbox.user_home()).unwrap();
    let task = [
        "--on", HOST, "consult", "--harness", "codex", "--model", "m-1", "Why?",
    ];
    let home = pair.sandbox.user_home();
    let run = pair.sandbox.prepare(&task).in_dir(&home).run();
    assert_eq!(
        (run.code, run.stdout.as_str()),
        (Some(0), "ANSWER\n"),
        "{}",
        run.stderr
    );

    let from_user = pair
        .sandbox
        .ork(&["--on", HOST, "mail", "send", "nobody", "hi"]);
    let reason = "error: builder: `nobody` is no other open session, and there is none\n";
    assert_eq!(from_user.stderr, reason);
}

#[test]
fn a_run_goes_on_there_when_the_connection_breaks() {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);
    pair.remote_script("codex", &format!("/bin/sleep 0.3\n{}", print(WORKERS[1].2)));
    let home = pair.remote_home.display();
    // Nobody reads what the other side says after that.
    let script = format!(
        "for last in \"$@\"; do :; done\n\
         cd '{home}' && /bin/cat > input\n\
         {{ /usr/bin/env -i HOME='{home}' SHELL=/bin/sh PATH=/usr/bin:/bin \\\n\
         /bin/sh -c \"$last\" < input 2>&1 | :; }} &\n\
         exit 255"
    );
    pair.sandbox.script("bin/ssh", &script);
    let task = [
        "--on", HOST, "run", "--harness", "codex", "--model", "m-1", "Go.",
    ];
    let home = pair.sandbox.user_home();
    let run = pair.sandbox.prepare(&task).in_dir(&home).run();
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(run.stderr.contains("it goes on there"), "{}", run.stderr);

    let record = pair.remote_home.join(".cache/ork/runs/1/record.json");
    wait_until("the end of the run", || {
        let text = fs::read_to_string(&record).unwrap_or_default();
        let record: Value = serde_json::from_str(&text).unwrap_or_default();
        record["seconds"].is_number()
    });
    let answer = pair.remote_ork(&["run", "follow", "1", "--json"]).stdout;
    let answer: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(answer["answer"], "ANSWER");
    assert!(answer["failure"].is_null(), "{answer}");
}

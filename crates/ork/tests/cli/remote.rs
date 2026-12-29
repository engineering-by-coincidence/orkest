//! Running commands on another machine through a stand-in `ssh` script.

mod delegation;
mod errors;
mod mail;

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::harness::{prompt, send};
use crate::support::{Invocation, Run, Sandbox};

pub(super) const HOST: &str = "builder";

/// Two machines inside one sandbox: the local user home and the home on `builder`.
pub(super) struct Pair {
    pub(super) sandbox: Sandbox,
    pub(super) remote_home: PathBuf,
}

impl Pair {
    pub(super) fn new() -> Self {
        let sandbox = Sandbox::new();
        let remote_home = sandbox.path("remote");
        let remote_bin = remote_home.join(".local/bin");
        fs::create_dir_all(&remote_bin).expect("remote bin can be created");
        symlink(env!("CARGO_BIN_EXE_ork"), remote_bin.join("ork"))
            .expect("remote ork link can be created");
        install_ssh(
            &sandbox.path("bin/ssh"),
            &remote_home,
            Some(&sandbox.path("ssh-args")),
            Some(&sandbox.path("ssh-env")),
        );
        Self {
            sandbox,
            remote_home,
        }
    }

    pub(super) fn allow_hosts(&self, hosts: &[&str]) -> PathBuf {
        let hosts: BTreeMap<_, _> = hosts.iter().map(|host| (host, json!({}))).collect();
        self.allow_raw(&json!({ "hosts": hosts }).to_string())
    }

    pub(super) fn allow_raw(&self, text: &str) -> PathBuf {
        write_policy(&self.sandbox.user_home(), text)
    }

    pub(super) fn ssh_was_called(&self) -> bool {
        self.sandbox.path("ssh-args").exists()
    }

    pub(super) fn clear_ssh_trace(&self) {
        let _ = fs::remove_file(self.sandbox.path("ssh-args"));
        let _ = fs::remove_file(self.sandbox.path("ssh-env"));
    }

    pub(super) fn ssh_args(&self) -> Vec<String> {
        let bytes = fs::read(self.sandbox.path("ssh-args")).expect("ssh was called");
        let mut parts: Vec<String> = bytes
            .split(|byte| *byte == 0)
            .map(|part| String::from_utf8(part.to_vec()).expect("ssh arg is UTF-8"))
            .collect();
        if parts.last().is_some_and(String::is_empty) {
            parts.pop();
        }
        parts
    }

    pub(super) fn ssh_env(&self) -> String {
        fs::read_to_string(self.sandbox.path("ssh-env")).expect("ssh was called")
    }

    pub(super) fn remote_script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.remote_home.join(".local/bin").join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("remote script can be written");
        fs::set_permissions(&path, PermissionsExt::from_mode(0o755))
            .expect("remote script is executable");
        path
    }

    /// Runs `ork` directly on `builder`, for setting up or inspecting remote state.
    pub(super) fn there(&self, arguments: &[&str]) -> Invocation {
        let path = format!(
            "{}:/usr/bin:/bin",
            self.remote_home.join(".local/bin").display()
        );
        self.sandbox
            .prepare(arguments)
            .in_dir(&self.remote_home)
            .env("HOME", &self.remote_home)
            .env("PATH", path)
    }

    pub(super) fn remote_ork(&self, arguments: &[&str]) -> Run {
        self.there(arguments).run()
    }
}

pub(super) fn write_policy(home: &Path, policy: &str) -> PathBuf {
    let file = home.join(".config/ork/policy.json");
    fs::create_dir_all(file.parent().expect("policy has parent")).expect("config dir created");
    fs::write(&file, policy).expect("policy written");
    file
}

/// Writes a POSIX stand-in `ssh` that logs its arguments and runs the last one in `target_home`.
pub(super) fn install_ssh(
    script_path: &Path,
    target_home: &Path,
    args_log: Option<&Path>,
    env_log: Option<&Path>,
) {
    let mut script = String::from("#!/bin/sh\n");
    if let Some(env_log) = env_log {
        let _ = writeln!(script, "/usr/bin/env > '{}'", env_log.display());
    }
    if let Some(args_log) = args_log {
        let _ = writeln!(script, ": > '{}'", args_log.display());
    }
    script.push_str("for arg in \"$@\"; do\n");
    if let Some(args_log) = args_log {
        let _ = writeln!(
            script,
            "    printf '%s\\0' \"$arg\" >> '{}'",
            args_log.display()
        );
    }
    let _ = writeln!(
        script,
        "    last=$arg\ndone\n\
         cd '{}' || exit 255\n\
         exec /usr/bin/env -i HOME='{}' SHELL=/bin/sh PATH=/usr/bin:/bin /bin/sh -c \"$last\"",
        target_home.display(),
        target_home.display()
    );
    fs::write(script_path, script).expect("ssh stand-in written");
    fs::set_permissions(script_path, PermissionsExt::from_mode(0o755))
        .expect("ssh stand-in executable");
}

/// This machine's short host name in lower case, without hardcoding any real machine name.
pub(super) fn this_machine() -> String {
    let output = Command::new("/usr/bin/uname")
        .arg("-n")
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .expect("uname runs");
    String::from_utf8(output.stdout)
        .expect("uname output is UTF-8")
        .trim()
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

#[test]
fn missing_policy_and_unlisted_hosts_are_refused_before_ssh() {
    let pair = Pair::new();
    let policy_path = pair.sandbox.user_home().join(".config/ork/policy.json");

    let no_policy = pair.sandbox.ork(&["--on", HOST, "status"]);
    assert_eq!(
        (no_policy.code, no_policy.stderr),
        (
            Some(1),
            format!(
                "error: the user does not allow the host {HOST}\n\
                 allowed: nothing\n\
                 only the user changes that, in {}\n",
                policy_path.display()
            )
        )
    );
    assert!(!pair.ssh_was_called());

    pair.allow_raw("{}");
    let no_key = pair.sandbox.ork(&["--on", HOST, "status"]);
    assert!(
        no_key.stderr.contains("\nallowed: nothing\n"),
        "{}",
        no_key.stderr
    );
    assert!(!pair.ssh_was_called());

    pair.allow_hosts(&["alpha", "beta.box_1"]);
    let unlisted = pair.sandbox.ork(&["--on", HOST, "status"]);
    assert_eq!(
        (unlisted.code, unlisted.stderr),
        (
            Some(1),
            format!(
                "error: the user does not allow the host {HOST}\n\
                 allowed: alpha, beta.box_1\n\
                 only the user changes that, in {}\n",
                policy_path.display()
            )
        )
    );
    assert!(!pair.ssh_was_called());
}

#[test]
fn bad_host_names_and_bad_policy_files_are_refused_before_ssh() {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);
    for bad in [
        "", "-oProxyCommand=sh", ".dot", "_under", "user@builder", "a/b", "a b",
    ] {
        let run = pair.sandbox.ork(&[&format!("--on={bad}"), "status"]);
        assert_eq!(run.code, Some(1), "{bad}");
        assert!(
            run.stderr.contains("does not allow the host"),
            "{}",
            run.stderr
        );
        let mail = pair
            .sandbox
            .ork(&["mail", "send", &format!("to@{bad}"), "hi"]);
        assert_eq!(mail.code, Some(1), "{bad}");
        assert!(
            mail.stderr.contains("does not allow the host"),
            "{}",
            mail.stderr
        );
    }
    assert!(!pair.ssh_was_called());

    for (raw, expected) in [
        (r#"{ "hosts": { "-bad": {} } }"#, "-bad: not a host name"),
        (
            r#"{ "hosts": { "user@builder": {} } }"#,
            "user@builder: not a host name",
        ),
        (r#"{ "hosts": { "": {} } }"#, ": not a host name"),
        (r#"{ "hosts": ["builder"] }"#, "expected a map"),
        (
            r#"{ "hosts": { "builder": { "projects": "/code" } } }"#,
            "projects: neither from / nor from ~",
        ),
        (
            r#"{ "hosts": { "builder": { "~/projects": "code" } } }"#,
            "code: neither from / nor from ~",
        ),
        (
            r#"{ "hosts": { "builder": {} }, "hosts": { "other": {} } }"#,
            "hosts: another entry is about hosts",
        ),
    ] {
        pair.allow_raw(raw);
        let run = pair.sandbox.ork(&["--on", HOST, "status"]);
        assert_eq!(run.code, Some(1), "{raw}");
        assert!(
            run.stderr.contains("could not read what the user allows")
                && run.stderr.contains(expected),
            "{raw}: {}",
            run.stderr
        );
        assert!(!pair.ssh_was_called());
    }
}

#[test]
fn ssh_gets_the_exact_flags_and_no_session_variables() {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);
    let session_vars = [
        "CLAUDECODE",
        "CLAUDE_CODE_SESSION_ID",
        "CODEX_SESSION_ID",
        "CODEX_THREAD_ID",
        "ANTIGRAVITY_ROOT_CONVERSATION_ID",
        "ANTIGRAVITY_CSRF_TOKEN",
        "OPENCODE",
        "OPENCODE_SESSION_ID",
        "KIRO_SESSION_ID",
    ];
    let mut env: Vec<(&str, &OsStr)> = session_vars
        .iter()
        .map(|name| (*name, OsStr::new("secret-session")))
        .collect();
    env.push(("UNRELATED_VAR", OsStr::new("kept")));
    let run = pair.sandbox.ork_with(&["--on", HOST, "status"], &env);
    assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""));
    assert_eq!(
        pair.ssh_args(),
        [
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "ForwardAgent=no",
            "-o",
            "ForwardX11=no",
            "-o",
            "ClearAllForwardings=yes",
            "-o",
            "RemoteCommand=none",
            "-o",
            "ConnectTimeout=10",
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=4",
            "--",
            HOST,
            r#"exec "$SHELL" -lc 'exec env "PATH=$HOME/.local/bin:$PATH" ork '\''status'\'''"#,
        ]
    );
    let seen_env = pair.ssh_env();
    assert!(seen_env.contains("UNRELATED_VAR=kept"), "{seen_env}");
    for var in session_vars {
        assert!(
            !seen_env.contains(&format!("{var}=")),
            "{var} leaked in:\n{seen_env}"
        );
    }
}

#[test]
fn status_and_cached_quota_run_on_the_other_machine() {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);

    send(&pair.sandbox, "codex", &prompt("codex", "local-only", "/"));
    let remote_event = prompt("claude-code", "rem-1", "/");
    let hook = pair
        .there(&["hook", "claude-code"])
        .input(&remote_event.to_string())
        .run();
    assert_eq!(hook.code, Some(0), "{}", hook.stderr);

    let status_text = pair.sandbox.ork(&["--on", HOST, "status"]);
    assert_eq!(
        (status_text.code, status_text.stderr.as_str()),
        (Some(0), "")
    );
    assert!(status_text.stdout.contains("claude-code"));
    assert!(!status_text.stdout.contains("codex"));

    let status_json = pair.sandbox.ork(&["status", "--on", HOST, "--json"]);
    assert_eq!(status_json.code, Some(0));
    let parsed: Value = serde_json::from_str(&status_json.stdout).unwrap();
    assert_eq!(parsed["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(parsed["sessions"][0]["id"], "rem-1");

    fs::create_dir_all(pair.remote_home.join(".claude")).unwrap();
    fs::write(
        pair.remote_home.join(".claude.json"),
        r#"{"oauthAccount":{"plan":"pro"}}"#,
    )
    .unwrap();
    pair.remote_script(
        "claude",
        r#"printf '%s\n' '{"is_error":false,"result":"Current session: 24% used"}'"#,
    );
    assert_eq!(pair.remote_ork(&["quota"]).code, Some(0));
    pair.remote_script("claude", "exit 99");

    let quota_text = pair.sandbox.ork(&["--on", HOST, "quota", "--cached"]);
    assert_eq!((quota_text.code, quota_text.stderr.as_str()), (Some(0), ""));
    assert!(quota_text.stdout.contains("76% left"));

    let quota_json = pair
        .sandbox
        .ork(&["quota", "--cached", "--json", "--on", HOST]);
    assert_eq!(quota_json.code, Some(0));
    let q_val: Value = serde_json::from_str(&quota_json.stdout).unwrap();
    assert_eq!(q_val["accounts"][0]["pools"][0]["windows"][0]["left"], 76.0);
}

#[test]
fn models_pass_on_text_json_and_remote_exit_codes() {
    let pair = Pair::new();
    pair.allow_hosts(&[HOST]);

    pair.remote_script(
        "opencode",
        "[ \"$*\" = models ] || exit 1\necho opencode/free",
    );
    let models_text = pair.sandbox.ork(&["--on", HOST, "models", "opencode"]);
    assert_eq!(
        (models_text.code, models_text.stdout.as_str()),
        (Some(0), "opencode  opencode/free\n")
    );
    let models_json = pair
        .sandbox
        .ork(&["models", "opencode", "--json", "--on", HOST]);
    assert_eq!(models_json.code, Some(0));
    let m_val: Value = serde_json::from_str(&models_json.stdout).unwrap();
    assert_eq!(m_val["models"][0]["id"], "opencode/free");

    pair.remote_script("claude", "echo 'offline' >&2; exit 1");
    let partial = pair.sandbox.ork(&["--on", HOST, "models"]);
    assert_eq!(partial.code, Some(1));
    assert_eq!(partial.stdout, "opencode  opencode/free\n");
}

#[test]
fn a_named_machine_can_supply_a_handoff_but_cannot_be_paused_remotely() {
    let pair = Pair::new();
    pair.allow_hosts(&["builder"]);
    let local = |flag: &str| {
        pair.sandbox
            .ork(&["--on", "builder", "gate", flag, "--json"])
    };
    assert_ne!(local("--pause").code, Some(0));
    assert!(!pair.ssh_was_called());
    assert_eq!(pair.remote_ork(&["gate", "--pause"]).code, Some(0));
    let run = local("--handoff");
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let report: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!(report["paused"], true);
    assert!(pair.ssh_was_called());
    assert!(!pair.sandbox.ork_home().exists());
}

//! Real process and lock tests with separate checkouts and no installed harnesses.
use super::scheduling::status;
use crate::support::{Running, Sandbox, wait_until};
use ork_gate::{Gate, Holder, Policy, Sample, Streams};
use std::fs;
use std::path::{Path, PathBuf};

const SPARE: Sample = Sample {
    processors: 12,
    busy_percent: 5,
    available_mib: 16384,
};

// Only the sandbox child executes this fixture. Use real locks and a deterministic host sample.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "Only the sandbox child reads its test fixture path and checkout"
)]
fn simulated_peer() {
    let Some(home) = std::env::var_os("ORK_TEST_PRIVATE_PEER_HOME") else {
        return;
    };
    let gate = Gate::new(&PathBuf::from(home));
    let job = Holder {
        directory: std::env::current_dir().unwrap(),
        harness: Some("codex".into()),
        command: "cargo build".into(),
        exclusion: None,
        pid: std::process::id(),
    };
    let turn = gate
        .enter(
            &job,
            Policy::Primary,
            ork_sessions::worktree,
            || Ok(SPARE),
            |_| {},
        )
        .unwrap();
    let streams = Streams {
        stdout: Box::new(std::io::sink()),
        stderr: None,
    };
    let result = ork_gate::run(
        &["cargo".into(), "build".into()],
        ("ORK_GATE_HELD", &job.pid.to_string()),
        Some(turn),
        None,
        streams,
    )
    .unwrap();
    assert!(result.success());
}

#[expect(
    clippy::disallowed_methods,
    reason = "Re-execute this test binary as an isolated peer process"
)]
fn simulated(s: &Sandbox, dir: &Path) -> Running {
    let exe = std::env::current_exe().expect("test binary");
    s.program(
        exe.to_str().expect("test path"),
        &["--exact", "gate::peers::simulated_peer"],
    )
    .env("ORK_TEST_PRIVATE_PEER_HOME", s.ork_home())
    .env("LC_ALL", "invalid_LOCALE")
    .in_dir(dir)
    .start()
}

fn start(s: &Sandbox, dir: &Path, var: &str, id: &str) -> Running {
    s.prepare(&["gate", "--", "cargo", "build"])
        .env(var, id)
        .in_dir(dir)
        .start()
}

fn setup() -> Sandbox {
    let s = Sandbox::new();
    s.script(
        "bin/cargo",
        "echo > started; while [ -e ../bin/cargo ] && [ ! -e release ]; do /bin/sleep 0.02; done",
    );
    s
}

fn release(job: Running, dir: &Path) {
    fs::write(dir.join("release"), "").expect("release test job");
    assert_eq!(job.finish().code, Some(0));
}

#[test]
fn one_harness_runs_three_independent_jobs_and_drains_before_an_exclusive_turn() {
    let s = setup();
    let (a, b) = s.repository();
    let c = s.path("third");
    fs::create_dir_all(c.join(".git")).unwrap();
    let host = start(&s, &a, "CODEX_SESSION_ID", "private1");
    wait_until("owner", || a.join("started").exists());
    let one = simulated(&s, &b);
    let two = simulated(&s, &c);
    wait_until("both independent peers", || {
        b.join("started").exists() && c.join("started").exists()
    });
    let active = status(&s);
    assert_eq!(active["peers"].as_array().unwrap().len(), 2);
    assert_eq!(active["holder"]["harness"], "codex");
    assert!(!active.to_string().contains("private1"));
    fs::write(s.path("check.sh"), "echo nested").unwrap();
    let nested = s
        .prepare(&["gate", "--", "/bin/sh", "check.sh"])
        .env("ORK_GATE_HELD", one.id().to_string())
        .run();
    assert_eq!(nested.stdout, "nested\n");
    let last = s.path("last");
    fs::create_dir_all(&last).unwrap();
    let next = s
        .prepare(&["gate", "--exclusive", "--", "cargo", "build"])
        .env("CODEX_SESSION_ID", "private4")
        .in_dir(&last)
        .start();
    wait_until("exclusive waiter", || status(&s)["queue"].is_array());
    release(host, &a);
    wait_until("peer drain", || {
        status(&s)["queue"][0]["reason"] == "finishing check"
    });
    release(two, &c);
    assert_eq!(status(&s)["holder"]["pid"], one.id());
    assert!(!last.join("started").exists());
    release(one, &b);
    release(next, &last);
    assert_eq!(status(&s)["is_taken"], false);
    let stats = super::stats::report(&s);
    assert_eq!(stats["periods"][0]["same_harness"]["runs"], 2);
    assert!(!stats.to_string().contains("private1"));
}

#[test]
fn a_name_left_by_an_earlier_holder_does_not_pass_while_peers_drain() {
    let s = setup();
    let (a, b) = s.repository();
    // A check that was killed long ago left its name.
    let old = r#"{"pid":7,"directory":"/","command":"old check"}"#;
    fs::create_dir_all(s.ork_home().join("gate")).unwrap();
    fs::write(s.ork_home().join("gate/check"), old).unwrap();
    let host = start(&s, &a, "CODEX_SESSION_ID", "one");
    wait_until("host", || a.join("started").exists());
    assert_eq!(fs::read(s.ork_home().join("gate/check")).unwrap(), b"");
    let left = host.id().to_string();
    let peer = simulated(&s, &b);
    wait_until("peer", || b.join("started").exists());
    let peer_id = peer.id();
    fs::write(s.ork_home().join("gate/check"), old).unwrap();
    release(host, &a);
    let last = s.path("last");
    fs::create_dir_all(&last).unwrap();
    let next = s
        .prepare(&["gate", "--exclusive", "--", "cargo", "build"])
        .in_dir(&last)
        .start();
    wait_until("peer drain", || {
        status(&s)["queue"][0]["reason"] == "finishing check"
    });
    // The host left this in the background, with its own variable.
    fs::write(s.path("check.sh"), "echo ran").unwrap();
    let stray = s
        .prepare(&["gate", "--", "/bin/sh", "check.sh"])
        .env("ORK_GATE_HELD", left)
        .start();
    wait_until("stray command waits", || {
        status(&s)["queue"].as_array().is_some_and(|q| q.len() == 2)
    });
    release(peer, &b);
    fs::write(last.join("release"), "").unwrap();
    let next = next.finish();
    assert_eq!(next.code, Some(0));
    let blocker = format!("[codex] (process {peer_id})");
    assert!(next.stderr.contains(&blocker), "{}", next.stderr);
    assert_eq!(stray.finish().stdout, "ran\n");
}

#[test]
fn peer_conflicts_and_other_harnesses_wait_behind_a_running_group() {
    let s = setup();
    let (a, b) = s.repository();
    let c = s.path("third");
    fs::create_dir_all(c.join(".git")).unwrap();
    let host = start(&s, &a, "CODEX_SESSION_ID", "first");
    wait_until("host", || a.join("started").exists());
    let peer = simulated(&s, &b);
    wait_until("peer", || b.join("started").exists());
    let duplicate = simulated(&s, &b);
    wait_until("same checkout", || {
        status(&s)["queue"][0]["reason"] == "same checkout"
    });
    drop(duplicate);
    let other = start(&s, &c, "CLAUDE_CODE_SESSION_ID", "fourth");
    wait_until("different harness", || {
        status(&s)["queue"][0]["reason"] == "check slot busy"
    });
    let independent = s.path("late");
    fs::create_dir_all(independent.join(".git")).unwrap();
    let late = s
        .prepare(&["gate", "--", "cargo", "test", "one_filter"])
        .env("CODEX_SESSION_ID", "fifth")
        .in_dir(&independent)
        .start();
    wait_until("earlier ticket", || {
        status(&s)["queue"][1]["reason"] == "earlier waiter"
    });
    assert!(!c.join("started").exists());
    drop(late);
    release(peer, &b);
    release(host, &a);
    release(other, &c);
}

#[test]
fn a_killed_peer_keeps_its_checkout_reserved_until_its_child_ends() {
    let s = setup();
    let (a, b) = s.repository();
    let host = start(&s, &a, "CODEX_SESSION_ID", "one");
    wait_until("host", || a.join("started").exists());
    let peer = simulated(&s, &b);
    wait_until("peer", || b.join("started").exists());
    let pid = peer.id();
    assert_eq!(
        s.program("/bin/kill", &["-KILL", &pid.to_string()])
            .run()
            .code,
        Some(0)
    );
    assert_eq!(peer.finish().code, None);
    let duplicate = simulated(&s, &b);
    wait_until("orphan still protected", || {
        status(&s)["queue"][0]["reason"] == "same checkout"
    });
    assert_eq!(status(&s)["peers"][0]["pid"], pid);
    drop(duplicate);
    release(host, &a);
    let successor = s
        .prepare(&["gate", "--exclusive", "--", "cargo", "test"])
        .in_dir(&a)
        .start();
    wait_until("orphan draining", || {
        status(&s)["queue"][0]["reason"] == "finishing check"
    });
    assert_eq!(status(&s)["holder"]["pid"], pid);
    fs::write(b.join("release"), "").unwrap();
    assert_eq!(successor.finish().code, Some(0));
}

#[test]
fn ambiguous_identity_cannot_join_a_harness_group() {
    let s = setup();
    let (a, b) = s.repository();
    let c = s.path("third");
    fs::create_dir_all(c.join(".git")).unwrap();
    let host = start(&s, &a, "CODEX_SESSION_ID", "one");
    wait_until("host", || a.join("started").exists());
    let peer = simulated(&s, &b);
    wait_until("peer", || b.join("started").exists());
    let mixed = s
        .prepare(&["gate", "--", "cargo", "build"])
        .env("CODEX_SESSION_ID", "three")
        .env("CLAUDE_CODE_SESSION_ID", "four")
        .in_dir(&c)
        .start();
    wait_until("mixed session waits", || {
        status(&s)["queue"][0]["reason"] == "check slot busy"
    });
    assert!(status(&s)["queue"][0]["holder"]["harness"].is_null());
    drop(mixed);
    let inherited = s
        .prepare(&["gate", "--", "cargo", "build"])
        .env("CODEX_SESSION_ID", "inherited")
        .env("OPENCODE", "1")
        .in_dir(&c)
        .start();
    wait_until("conflicting indicator", || {
        status(&s)["queue"][0]["holder"]["pid"] == inherited.id()
    });
    assert!(status(&s)["queue"][0]["holder"]["harness"].is_null());
    drop(inherited);
    release(peer, &b);
    release(host, &a);
}

#[test]
fn only_literal_local_node_test_files_can_share() {
    let s = Sandbox::new();
    let (dir, outside) = s.repository();
    fs::create_dir(dir.join("directory.test.js")).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("linked")).unwrap();
    fs::write(outside.join("a.test.js"), "").unwrap();
    let policy = |file: &str| {
        Policy::in_directory(&["node".into(), "--test".into(), file.into()], Some(&dir))
    };
    for file in ["a.test.js", "b.test.mjs", "c.test.cjs"] {
        fs::write(dir.join(file), "").unwrap();
        assert_eq!(policy(file), Policy::Primary);
    }
    for file in ["{a,b}.test.js", "t[i]ming.test.js", "timing.test.js"] {
        fs::write(dir.join(file), "").unwrap();
        assert_eq!(policy(file), Policy::Exclusive);
    }
    for file in ["linked/a.test.js", "directory.test.js", "missing.test.js"] {
        assert_eq!(policy(file), Policy::Exclusive);
    }
}

#[test]
fn a_same_harness_waiter_cannot_reserve_the_foreign_check_slot() {
    let s = setup();
    let (a, b) = s.repository();
    fs::create_dir_all(s.path("third/.git")).unwrap();
    // A process reports its real directory. The temporary one is behind a link on macOS.
    let c = fs::canonicalize(s.path("third")).unwrap();
    let host = start(&s, &a, "CODEX_SESSION_ID", "first");
    wait_until("host", || a.join("started").exists());
    let build = start(&s, &a, "CODEX_SESSION_ID", "second");
    wait_until("conflict", || {
        status(&s)["queue"][0]["reason"] == "same checkout"
    });
    let local = s
        .prepare(&["gate", "--", "cargo", "test", "filter"])
        .env("CODEX_SESSION_ID", "third")
        .in_dir(&b)
        .start();
    wait_until("local waits", || {
        status(&s)["queue"][1]["reason"] == "earlier waiter"
    });
    let gate = Gate::new(&s.ork_home());
    let job = Holder {
        directory: c,
        harness: Some("claude-code".into()),
        command: "cargo test".into(),
        exclusion: None,
        pid: 42,
    };
    let turn = gate
        .enter(
            &job,
            Policy::Focused,
            ork_sessions::worktree,
            || Ok(SPARE),
            |by| panic!("foreign check was blocked by {by:?}; {}", status(&s)),
        )
        .unwrap();
    assert_eq!(status(&s)["companion"]["pid"], 42);
    drop(turn);
    drop(local);
    drop(build);
    release(host, &a);
}

#[test]
fn a_foreign_check_does_not_pass_a_same_harness_check_at_the_head_of_the_queue() {
    let s = setup();
    let (a, b) = s.repository();
    fs::create_dir_all(s.path("third/.git")).unwrap();
    fs::create_dir_all(s.path("fourth/.git")).unwrap();
    let host = start(&s, &a, "CODEX_SESSION_ID", "first");
    wait_until("host", || a.join("started").exists());
    let job = Holder {
        directory: fs::canonicalize(s.path("third")).unwrap(),
        harness: Some("claude-code".into()),
        command: "cargo test".into(),
        exclusion: None,
        pid: 42,
    };
    let turn = Gate::new(&s.ork_home())
        .enter(
            &job,
            Policy::Focused,
            ork_sessions::worktree,
            || Ok(SPARE),
            |by| panic!("the slot was free, but {by:?} blocks it"),
        )
        .unwrap();
    let check = |directory: &Path, variable: &str| {
        s.prepare(&["gate", "--", "cargo", "test", "filter"])
            .env(variable, "check")
            .in_dir(directory)
            .start()
    };
    let head = check(&b, "CODEX_SESSION_ID");
    wait_until("head", || {
        status(&s)["queue"][0]["reason"] == "check slot busy"
    });
    let late = check(&s.path("fourth"), "CLAUDE_CODE_SESSION_ID");
    wait_until("the later check yields", || {
        status(&s)["queue"][1]["reason"] == "earlier waiter"
    });
    drop(late);
    drop(head);
    drop(turn);
    release(host, &a);
}

#[test]
fn foreign_files_survive_and_a_fourth_job_waits_on_twelve_cpus() {
    let s = setup();
    let (a, b) = s.repository();
    let dir = s.ork_home().join("gate/peers");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("999999"), "unrelated").unwrap();
    fs::write(
        dir.join("77"),
        r#"{"pid":77,"directory":"/","command":"build"}"#,
    )
    .unwrap();
    fs::write(
        dir.join("78"),
        r#"{"pid":78,"directory":"/","command":"build","ork_peer":true}"#,
    )
    .unwrap();
    // A job was killed before it could sign.
    fs::write(dir.join("79"), "").unwrap();
    std::os::unix::fs::symlink(dir.join("999999"), dir.join("999998")).unwrap();
    let host = start(&s, &a, "CODEX_SESSION_ID", "first");
    wait_until("host", || a.join("started").exists());
    let peer = simulated(&s, &b);
    wait_until("peer", || b.join("started").exists());
    let c = s.path("third");
    let fourth_dir = s.path("fourth");
    for path in [&c, &fourth_dir] {
        fs::create_dir_all(path.join(".git")).unwrap();
    }
    let third = simulated(&s, &c);
    wait_until("third", || c.join("started").exists());
    let fourth = simulated(&s, &fourth_dir);
    wait_until("capacity", || {
        status(&s)["queue"][0]["reason"] == "CPU busy"
    });
    assert!(!fourth_dir.join("started").exists());
    release(third, &c);
    wait_until("slot reused", || fourth_dir.join("started").exists());
    release(fourth, &fourth_dir);
    release(peer, &b);
    release(host, &a);
    assert_eq!(fs::read_to_string(dir.join("999999")).unwrap(), "unrelated");
    assert!(dir.join("999998").is_symlink());
    assert!(dir.join("77").exists());
    assert!(!dir.join("78").exists());
    assert!(!dir.join("79").exists());
}

#[test]
fn a_symlinked_peer_directory_cannot_redirect_registration() {
    let s = setup();
    let (a, b) = s.repository();
    let gate = Gate::new(&s.ork_home());
    let host = start(&s, &a, "CODEX_SESSION_ID", "first");
    wait_until("host", || a.join("started").exists());
    let outside = s.path("elsewhere");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("7"), "unrelated").unwrap();
    std::os::unix::fs::symlink(&outside, s.ork_home().join("gate/peers")).unwrap();
    let peer = simulated(&s, &b);
    wait_until("queued", || {
        fs::read_dir(s.ork_home().join("gate/waiting")).is_ok_and(|mut d| d.next().is_some())
    });
    assert!(gate.holds(host.id()));
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
    assert_eq!(fs::read_to_string(outside.join("7")).unwrap(), "unrelated");
    drop(peer);
    release(host, &a);
}

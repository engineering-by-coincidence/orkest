//! Real process and lock tests with separate checkouts and no installed harnesses.
use super::scheduling::status;
use crate::support::{Running, Sandbox, wait_until};
use std::fs;
use std::path::Path;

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
    let one = start(&s, &b, "CODEX_SESSION_ID", "private2");
    let two = start(&s, &c, "CODEX_SESSION_ID", "private3");
    wait_until("both independent peers", || {
        b.join("started").exists() && c.join("started").exists()
    });
    let active = status(&s);
    assert_eq!(active["peers"].as_array().unwrap().len(), 2);
    assert_eq!(active["holder"]["harness"], "codex");
    assert!(!active.to_string().contains("private"));
    let next = s
        .prepare(&["gate", "--exclusive", "--", "cargo", "build"])
        .env("CODEX_SESSION_ID", "private4")
        .in_dir(&a)
        .start();
    wait_until("exclusive waiter", || status(&s)["queue"].is_array());
    release(host, &a);
    wait_until("peer drain", || {
        status(&s)["queue"][0]["reason"] == "finishing check"
    });
    release(two, &c);
    assert_eq!(status(&s)["holder"]["pid"], one.id());
    release(one, &b);
    assert_eq!(next.finish().code, Some(0));
    assert_eq!(status(&s)["is_taken"], false);
    let stats = super::stats::report(&s);
    assert_eq!(stats["periods"][0]["same_harness"]["runs"], 2);
    assert!(!stats.to_string().contains("private"));
}

#[test]
fn peer_conflicts_and_other_harnesses_wait_behind_a_running_group() {
    let s = setup();
    let (a, b) = s.repository();
    let c = s.path("third");
    fs::create_dir_all(c.join(".git")).unwrap();
    let host = start(&s, &a, "CODEX_SESSION_ID", "first");
    wait_until("host", || a.join("started").exists());
    let peer = start(&s, &b, "CODEX_SESSION_ID", "second");
    wait_until("peer", || b.join("started").exists());
    let duplicate = start(&s, &b, "CODEX_SESSION_ID", "third");
    wait_until("same checkout", || {
        status(&s)["queue"][0]["reason"] == "same checkout"
    });
    drop(duplicate);
    let other = start(&s, &c, "CLAUDE_CODE_SESSION_ID", "fourth");
    wait_until("different harness", || {
        status(&s)["queue"][0]["reason"] == "check slot busy"
    });
    let late = start(&s, &a, "CODEX_SESSION_ID", "fifth");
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
    let peer = start(&s, &b, "CODEX_SESSION_ID", "two");
    wait_until("peer", || b.join("started").exists());
    let pid = peer.id();
    assert_eq!(
        s.program("/bin/kill", &["-KILL", &pid.to_string()])
            .run()
            .code,
        Some(0)
    );
    assert_eq!(peer.finish().code, None);
    let duplicate = start(&s, &b, "CODEX_SESSION_ID", "three");
    wait_until("orphan still protected", || {
        status(&s)["queue"][0]["reason"] == "same checkout"
    });
    assert_eq!(status(&s)["peers"][0]["pid"], pid);
    fs::write(b.join("release"), "").unwrap();
    assert_eq!(duplicate.finish().code, Some(0));
    release(host, &a);
}

#[test]
fn ambiguous_identity_cannot_join_a_harness_group() {
    let s = setup();
    let (a, b) = s.repository();
    let c = s.path("third");
    fs::create_dir_all(c.join(".git")).unwrap();
    let host = start(&s, &a, "CODEX_SESSION_ID", "one");
    wait_until("host", || a.join("started").exists());
    let peer = start(&s, &b, "CODEX_SESSION_ID", "two");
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
    release(peer, &b);
    release(host, &a);
}

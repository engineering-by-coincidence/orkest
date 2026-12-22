//! The sandbox itself, as far as other tests rely on it.

use std::fs;

use crate::support::Sandbox;

#[test]
fn input_reaches_the_program_and_then_ends() {
    let run = Sandbox::new()
        .program("/bin/cat", &[])
        .input("one\ntwo")
        .run();
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout, "one\ntwo");
}

#[test]
fn the_binary_runs_beside_a_started_program() {
    let sandbox = Sandbox::new();
    let script = "until [ -e ready ]; do /bin/sleep 0.01; done; echo released";
    let waiting = sandbox.program("/bin/sh", &["-c", script]).start();
    assert_eq!(sandbox.ork(&["paths"]).code, Some(0));
    fs::write(sandbox.path("ready"), "").unwrap();
    assert_eq!(waiting.finish().stdout, "released\n");
}

#[test]
fn a_program_nobody_waits_for_is_stopped() {
    let sandbox = Sandbox::new();
    let sleeping = sandbox.program("/bin/sleep", &["60"]).start();
    let id = sleeping.id().to_string();
    let probe = || sandbox.program("/bin/kill", &["-0", &id]).run().code;
    assert_eq!(probe(), Some(0));
    drop(sleeping);
    assert_ne!(probe(), Some(0));
}

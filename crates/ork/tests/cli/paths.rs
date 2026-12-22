//! ork paths.

use std::ffi::OsStr;

use serde_json::{Value, json};

use crate::support::Sandbox;

#[test]
fn the_default_home_sits_under_the_user_home() {
    let sandbox = Sandbox::new();
    let run = sandbox.ork(&["paths", "--json"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let report: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!(
        report,
        json!({ "home": sandbox.user_home().join(".cache/ork"), "source": "default" })
    );
}

#[test]
fn the_variable_overrides_the_default() {
    let sandbox = Sandbox::new();
    let state = sandbox.path("state");
    let run = sandbox.ork_with(&["paths", "--json"], &[("ORK_HOME", state.as_os_str())]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let report: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!(report, json!({ "home": state, "source": "ORK_HOME" }));
}

#[test]
fn the_text_report_names_the_home() {
    let sandbox = Sandbox::new();
    let state = sandbox.path("state");
    let run = sandbox.ork_with(&["paths"], &[("ORK_HOME", state.as_os_str())]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(
        run.stdout,
        format!("home    {}\nsource  ORK_HOME\n", state.display())
    );
}

#[test]
fn a_relative_home_is_refused() {
    let sandbox = Sandbox::new();
    let run = sandbox.ork_with(&["paths"], &[("ORK_HOME", OsStr::new("state"))]);
    assert_eq!(run.code, Some(1));
    assert!(run.stdout.is_empty(), "{}", run.stdout);
    assert_eq!(
        run.stderr,
        "error: the ork home must be an absolute path, got state\n"
    );
}

#[test]
fn without_a_user_home_nothing_is_guessed() {
    let sandbox = Sandbox::new();
    let unset = sandbox.prepare(&["paths"]).without("HOME").run();
    let empty = sandbox.prepare(&["paths"]).env("HOME", "").run();
    for run in [unset, empty] {
        assert_eq!(run.code, Some(1), "{}", run.stdout);
        assert_eq!(
            run.stderr,
            "error: no home directory found; set ORK_HOME to an absolute path\n"
        );
    }
}

#[test]
fn asking_for_paths_creates_nothing() {
    let sandbox = Sandbox::new();
    let state = sandbox.path("state");
    let run = sandbox.ork_with(&["paths"], &[("ORK_HOME", state.as_os_str())]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!state.exists());
}

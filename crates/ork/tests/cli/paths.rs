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
        json!({ "home": sandbox.user_home().join(".ork"), "source": "default" })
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
fn asking_for_paths_creates_nothing() {
    let sandbox = Sandbox::new();
    let state = sandbox.path("state");
    let run = sandbox.ork_with(&["paths"], &[("ORK_HOME", state.as_os_str())]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!state.exists());
}

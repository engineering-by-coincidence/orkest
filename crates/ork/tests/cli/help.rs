//! The command surface. Any change to it shows up as a snapshot diff.

use crate::support::{Sandbox, assert_snapshot};

#[test]
fn help_lists_the_command_surface() {
    let run = Sandbox::new().ork(&["--help"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_snapshot("help.txt", &run.stdout);
}

#[test]
fn an_unknown_command_is_a_usage_error() {
    let run = Sandbox::new().ork(&["no-such-command"]);
    assert_eq!(run.code, Some(2));
    assert!(run.stdout.is_empty(), "{}", run.stdout);
    assert!(
        run.stderr.contains("unrecognized subcommand"),
        "{}",
        run.stderr
    );
}

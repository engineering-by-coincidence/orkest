//! The command surface. Any change to it shows up as a snapshot diff.

use std::iter;
use std::os::unix::fs::symlink;

use crate::support::{Sandbox, assert_snapshot};

/// What a program says about one of its commands, and about each one that it lists there.
fn help(sandbox: &Sandbox, program: &str, command: &[&str]) -> Vec<String> {
    let arguments = [command, &["--help"]].concat();
    let run = sandbox.program(program, &arguments).run();
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let list = run.stdout.lines().skip_while(|line| *line != "Commands:");
    let names = list
        .skip(1)
        .map_while(|line| line.split_whitespace().next());
    // That one only repeats the others.
    let names = names.filter(|name| *name != "help");
    let others = names.flat_map(|name| help(sandbox, program, &[command, &[name]].concat()));
    let name = program.rsplit('/').next().unwrap_or_default();
    let lines: Vec<_> = run.stdout.lines().map(str::trim_end).collect();
    let text = format!("$ {name} {}\n{}\n", arguments.join(" "), lines.join("\n"));
    iter::once(text).chain(others).collect()
}

#[test]
fn help_lists_the_command_surface() {
    let texts = help(&Sandbox::new(), env!("CARGO_BIN_EXE_ork"), &[]);
    assert_snapshot("help.txt", &texts.join("\n"));
}

#[test]
fn no_help_text_names_the_program() {
    let sandbox = Sandbox::new();
    // It can be installed under any name. Here both `ork` and `ork2` would be another program.
    let program = sandbox.path("bin/tool");
    symlink(env!("CARGO_BIN_EXE_ork"), &program).unwrap();
    for text in help(&sandbox, program.to_str().unwrap(), &[]) {
        let mut words = text.split(|letter: char| !letter.is_alphanumeric());
        assert!(!words.any(|word| word.starts_with("ork")), "{text}");
    }
}

#[test]
fn the_version_is_that_of_the_build() {
    let version = concat!("ork ", env!("CARGO_PKG_VERSION"), "\n");
    for option in ["--version", "-V"] {
        let run = Sandbox::new().ork(&[option]);
        assert_eq!((run.code, run.stdout.as_str()), (Some(0), version));
    }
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

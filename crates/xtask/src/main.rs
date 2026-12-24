//! Developer tasks: the gate, the test runner and the git hooks.
//!
//! Standard library only, so it builds in a moment and never waits on a dependency.

mod adapters;
mod console;
mod context;
mod gate;
mod hooks;
mod install;
mod install_report;
mod previous;
mod process;
mod structure;

use std::process::ExitCode;

use crate::context::Context;

const USAGE: &str = "\
usage: cargo xtask <task>

  check [--full]   format, lint and structure gate; --full adds the dependency audit
  test             run every test, two at a time
  bless            rewrite the snapshots from current output
  fix              apply formatting and lint fixes
  install [--check] [--desktop]
                   build ork, install it into ~/.local/bin and set up the machine
  setup            point git at the hooks in .githooks
  hook <name> ...  run one git hook; the scripts in .githooks call this";

#[expect(
    clippy::disallowed_methods,
    reason = "the arguments are read here and passed down"
)]
fn main() -> ExitCode {
    let context = Context::capture();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let passed = match words.as_slice() {
        ["check"] => gate::check(&context, false),
        ["check", "--full"] => gate::check(&context, true),
        ["test"] => gate::test(&context),
        ["bless"] => gate::bless(&context),
        ["fix"] => gate::fix(&context),
        ["install", rest @ ..] => {
            if let Some(options) = install::parse_options(rest) {
                install::command(&context, options)
            } else {
                console::say(USAGE);
                false
            }
        }
        ["setup"] => hooks::enable(&context),
        ["hook", name, rest @ ..] => hooks::run(&context, name, rest),
        _ => {
            console::say(USAGE);
            false
        }
    };
    if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

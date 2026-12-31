//! The ork binary: parse the arguments, run one command, report, exit.
//!
//! This crate holds no logic of its own. Commands call library crates and return
//! typed reports; the output module is the only code that writes to the terminal.

mod age;
mod cli;
mod commands;
mod environment;
mod error;
mod herdr;
mod output;
mod table;
mod texts;
mod view;

use std::process::ExitCode;

use clap::Parser;

use crate::cli::Cli;
use crate::environment::Environment;

fn main() -> ExitCode {
    let environment = Environment::capture();
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return usage(&error, &environment),
    };
    match commands::run(&cli, &environment) {
        Ok(code) => code,
        Err(error) if error.is_closed_pipe() => ExitCode::SUCCESS,
        Err(error) => {
            output::failure(&error);
            if environment.is_kiro_hook {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

/// Reports a usage error, or prints the help or version that was asked for.
fn usage(error: &clap::Error, environment: &Environment) -> ExitCode {
    // If this cannot be printed there is nowhere left to report it.
    let _ = error.print();
    match error.exit_code() {
        0 => ExitCode::SUCCESS,
        _ if environment.is_kiro_hook => ExitCode::SUCCESS,
        // From a hook, a harness takes code 2 as an order to block the agent's command.
        _ if environment.is_hook => ExitCode::FAILURE,
        _ => ExitCode::from(2),
    }
}

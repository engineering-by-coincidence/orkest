//! The ork binary: parse the arguments, run one command, report, exit.
//!
//! This crate holds no logic of its own. Commands call library crates and return
//! typed reports; the output module is the only code that writes to the terminal.

mod cli;
mod commands;
mod environment;
mod error;
mod output;

use std::process::ExitCode;

use clap::Parser;

use crate::cli::Cli;
use crate::environment::Environment;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let environment = Environment::capture();
    match commands::run(&cli, &environment) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.is_closed_pipe() => ExitCode::SUCCESS,
        Err(error) => {
            output::failure(&error);
            ExitCode::FAILURE
        }
    }
}

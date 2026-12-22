//! One module per command. A command returns a typed report, or passes on what it runs.

mod gate;
mod hook;
mod paths;

use std::process::ExitCode;

use ork_home::Home;

use crate::cli::{Cli, Command};
use crate::environment::Environment;
use crate::error::Error;
use crate::output::{self, Format};

pub(crate) fn run(cli: &Cli, environment: &Environment) -> Result<ExitCode, Error> {
    let format = Format::from_json_flag(cli.json);
    match &cli.command {
        Command::Gate { command } => gate::run(command, environment),
        Command::Hook => {
            if let Some(answer) = hook::run(environment)? {
                output::json(&answer)?;
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Paths => {
            output::emit(&paths::run(environment)?, format)?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn home(environment: &Environment) -> Result<Home, Error> {
    let home = Home::resolve(
        environment.ork_home.as_deref(),
        environment.user_home.as_deref(),
    )?;
    Ok(home)
}

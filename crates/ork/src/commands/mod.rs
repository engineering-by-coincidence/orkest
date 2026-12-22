//! One module per command. Each returns a typed report and none of them prints.

mod paths;

use crate::cli::{Cli, Command};
use crate::environment::Environment;
use crate::error::Error;
use crate::output::{self, Format};

pub(crate) fn run(cli: &Cli, environment: &Environment) -> Result<(), Error> {
    let format = Format::from_json_flag(cli.json);
    match &cli.command {
        Command::Paths => output::emit(&paths::run(environment)?, format),
    }
}

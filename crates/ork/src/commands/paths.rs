//! ork paths: where ork keeps its state.

use std::fmt;
use std::path::PathBuf;

use ork_home::Home;
use serde::Serialize;

use crate::environment::Environment;
use crate::error::Error;

#[derive(Debug, Serialize)]
pub(crate) struct Paths {
    home: PathBuf,
    source: &'static str,
}

impl fmt::Display for Paths {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "home    {}\nsource  {}",
            self.home.display(),
            self.source
        )
    }
}

pub(crate) fn run(environment: &Environment) -> Result<Paths, Error> {
    let home = Home::resolve(
        environment.ork_home.as_deref(),
        environment.user_home.as_deref(),
    )?;
    Ok(Paths {
        home: home.root().to_path_buf(),
        source: home.source().as_str(),
    })
}

//! What leads to a session from outside, for whoever wants to wake it.
//!
//! It is not a part of the session, because it can hold a secret that no report should show.

use std::collections::BTreeMap;
use std::{fs, io};

use ork_home::replace;
use serde::{Deserialize, Serialize};

use crate::{ROUTE, Session, Sessions};

#[derive(Deserialize, Eq, PartialEq, Serialize)]
struct Route {
    /// The process that it leads to.
    process: u32,
    variables: BTreeMap<String, String>,
}

impl Sessions {
    /// Notes the variables that lead to a session.
    pub fn set_route(
        &self,
        session: &Session,
        variables: &BTreeMap<String, String>,
    ) -> io::Result<()> {
        if self.route(session).as_ref() == Some(variables) {
            return Ok(());
        }
        let path = self.path(&session.harness, &session.id);
        let route = Route {
            process: session.process,
            variables: variables.clone(),
        };
        replace(&path.with_extension(ROUTE), &serde_json::to_vec(&route)?)
    }

    /// The variables that lead to a session, unless it was opened again in another process since.
    pub fn route(&self, session: &Session) -> Option<BTreeMap<String, String>> {
        let path = self.path(&session.harness, &session.id);
        let route = fs::read(path.with_extension(ROUTE)).ok()?;
        let route: Route = serde_json::from_slice(&route).ok()?;
        (route.process == session.process).then_some(route.variables)
    }
}

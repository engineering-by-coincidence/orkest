//! The sub-agents of a session that work now.

use std::collections::BTreeMap;
use std::io;

use serde::{Deserialize, Serialize};

use crate::{Session, Sessions, Sighting, State};

/// A sub-agent of a session that works now.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Agent {
    pub id: String,
    pub kind: Option<String>,
    /// When it began to work, in seconds since 1970.
    pub since: u64,
}

/// How an event changes the list of sub-agents of a session.
#[derive(Clone, Copy)]
pub enum SubAgents<'a> {
    /// Leave them as they are.
    Keep,
    /// Empty the list.
    Clear,
    /// Empty the list when a new turn begins, that is when the session was not working.
    NewTurn,
    /// Keep only those with these ids.
    Retain(&'a [String]),
}

/// A sub-agent as one of its events shows it.
#[derive(Clone, Copy)]
pub struct SubAgent<'a> {
    pub id: &'a str,
    pub kind: Option<&'a str>,
    pub is_asking: bool,
}

impl Sessions {
    /// Notes that a sub-agent of a session is at work.
    pub fn sub_agent_works(
        &self,
        harness: &str,
        id: &str,
        agent: SubAgent<'_>,
        now: u64,
    ) -> io::Result<bool> {
        self.change(harness, id, now, |session| {
            match session.agents.iter_mut().find(|it| it.id == agent.id) {
                Some(existing) if existing.kind.is_none() => {
                    existing.kind = agent.kind.map(str::to_owned);
                }
                Some(_) => {}
                None => session.agents.push(Agent {
                    id: agent.id.to_owned(),
                    kind: agent.kind.map(str::to_owned),
                    since: now,
                }),
            }
            if agent.is_asking {
                session.asking.insert(agent.id.to_owned(), now);
            } else {
                session.asking.remove(agent.id);
            }
        })
    }

    /// Notes that a sub-agent of a session has ended.
    pub fn sub_agent_stops(
        &self,
        harness: &str,
        id: &str,
        agent: &str,
        now: u64,
    ) -> io::Result<bool> {
        self.change(harness, id, now, |session| {
            session.agents.retain(|it| it.id != agent);
            session.asking.remove(agent);
        })
    }

    /// The open session whose active sub-agents include one of `(harness, id)`.
    pub(crate) fn by_sub_agent(&self, ids: &[(&str, &str)], now: u64) -> Option<Session> {
        self.open(now).ok()?.into_iter().find(|s| {
            ids.iter()
                .any(|(h, id)| s.harness == *h && s.agents.iter().any(|a| a.id == *id))
        })
    }
}

/// The sub-agents and questions that stay after a sighting of the session itself.
pub(crate) fn retained(
    before: Option<&Session>,
    seen: &Sighting<'_>,
) -> (Vec<Agent>, BTreeMap<String, u64>) {
    let was_working = before.is_some_and(|before| before.state == State::Working);
    let agents = match (before, seen.sub_agents) {
        (None, _) | (_, SubAgents::Clear) => Vec::new(),
        (Some(_), SubAgents::NewTurn) if !was_working => Vec::new(),
        (Some(before), SubAgents::Keep | SubAgents::NewTurn) => before.agents.clone(),
        (Some(before), SubAgents::Retain(running)) => before
            .agents
            .iter()
            .filter(|agent| running.contains(&agent.id))
            .cloned()
            .collect(),
    };
    let mut asking = before.map_or_else(BTreeMap::new, |before| before.asking.clone());
    // Its own agent has gone on or is done. A sub-agent can still wait while the session works.
    asking.retain(|agent, _| {
        agent != seen.id
            && seen.state == State::Working
            && match seen.sub_agents {
                SubAgents::Keep => true,
                SubAgents::Clear => false,
                SubAgents::NewTurn => was_working,
                SubAgents::Retain(running) => running.contains(agent),
            }
    });
    (agents, asking)
}

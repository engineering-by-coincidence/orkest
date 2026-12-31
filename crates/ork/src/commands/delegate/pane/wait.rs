//! Waiting for the end of a turn in a pane, and passing on what happens there meanwhile.

use std::thread;
use std::time::{Duration, Instant};

use ork_delegation::{Change, Doing, Ending, Notice, Run, Runs, Sight, TurnWatch};
use ork_herdr::Shown;
use ork_home::Home;
use ork_mail::{Answer, Letter, Mail, ORK};
use ork_sessions::{Session, Sessions, State};

use super::place::{check_account, note_failure, other_session, shown};
use crate::commands::mail;
use crate::environment::{self, Environment};
use crate::output;
use crate::texts;

/// How often to look at the session.
const PAUSE: Duration = Duration::from_millis(250);

/// How often to look at what its harness has written down. That is more to read.
const READING: Duration = Duration::from_secs(2);

pub(super) struct Wait<'a> {
    run: &'a mut Run,
    /// Who hears about it.
    caller: Option<&'a Session>,
    home: &'a Home,
    sessions: Sessions,
    /// When this looked last at what its harness has written down.
    read: Instant,
    environment: &'a Environment,
}

impl<'a> Wait<'a> {
    pub(super) fn new(
        run: &'a mut Run,
        caller: Option<&'a Session>,
        home: &'a Home,
        environment: &'a Environment,
    ) -> Self {
        Self {
            run,
            caller,
            home,
            sessions: Sessions::new(home.root()),
            read: Instant::now(),
            environment,
        }
    }

    /// Waits until the turn is over that begins with a message, or with the first prompt of the session.
    /// An error is a reason not to wait any longer, whatever the agent does.
    pub(super) fn until_over(
        &mut self,
        limit: Duration,
        message: Option<&mail::Report>,
    ) -> Result<Ending, String> {
        let mail = Mail::new(self.home.root());
        let mut watch = TurnWatch::new(limit, message.is_none());
        let start = Instant::now();
        loop {
            let (is_there, session) = self.look()?;
            if let Some(reason) = self.run.credit_stop() {
                return Err(format!("{reason}; its session goes on in the pane"));
            }
            let sight = Sight {
                is_there,
                has_begun: message.map_or_else(
                    || session.as_ref().is_some_and(|it| it.started.is_some()),
                    |message| message.is_read(&mail) || self.has_failed(session.as_ref()),
                ),
                doing: session.as_ref().map(doing),
            };
            match watch.see(start.elapsed(), sight) {
                Some(Change::Over(ending)) => return Ok(ending),
                Some(Change::Notice(notice)) => self.pass_on(notice, session.as_ref()),
                None => thread::sleep(PAUSE),
            }
        }
    }

    /// Whether the pane is there, and the open session of the agent. The first one in the pane is that, and
    /// what another one says is for its user alone.
    fn look(&mut self) -> Result<(bool, Option<Session>), String> {
        let record = &self.run.record;
        let shown = shown(record, self.environment);
        if let Some(other) = other_session(record, shown.as_ref(), &self.sessions) {
            return Err(texts::replaced_by(record.id, &other.name));
        }
        let known = record.order.session.as_ref();
        let id = match &shown {
            Some(Shown::Session(id)) => known.or(Some(id)),
            _ => known,
        };
        let now = environment::now().as_secs();
        let session = id.and_then(|id| self.sessions.get(&record.order.harness, id, now));
        let is_there = match shown {
            Some(shown) => shown != Shown::Gone,
            // Without the core only the session tells. The core can also be about to start again.
            None => known.is_none() || session.is_some(),
        };
        if let Some(session) = &session {
            // It costs no more than that nobody can go on with it by its number.
            let _ = self.run.set_session(&session.id);
            check_account(&self.run.record, session)?;
            if self.read.elapsed() >= READING {
                self.read = Instant::now();
                note_failure(session, self.home);
            }
        }
        Ok((is_there, session))
    }

    /// True when the last turn of the agent has failed. A message that it did not read before that does not
    /// wake it any more.
    fn has_failed(&self, session: Option<&Session>) -> bool {
        let is_idle = session.is_some_and(|it| it.state == State::Idle);
        let runs = Runs::new(self.home.root());
        is_idle
            && runs
                .said(self.run.record.id)
                .last()
                .is_some_and(|it| it.is_failure)
    }

    /// Tells the one who waits, in the name of the agent if that has a session.
    fn pass_on(&self, notice: Notice, session: Option<&Session>) {
        let record = &self.run.record;
        let terminal = record.terminal.as_deref().unwrap_or_default();
        let text = texts::pane_notice(notice, record.id, terminal);
        output::note(&text);
        let Some(caller) = self.caller else {
            return;
        };
        let letter = Letter {
            from: session.map_or(ORK, |it| it.name.as_str()),
            harness: session.map(|it| it.harness.as_str()),
            text: &text,
            is_quiet: false,
            to_project: false,
        };
        let sent = mail::pass_on(
            self.home,
            letter,
            caller.clone(),
            Answer::Elsewhere,
            self.environment,
        );
        if let Err(error) = sent {
            output::note(&format!("could not pass that on: {error}"));
        }
    }
}

fn doing(session: &Session) -> Doing {
    match session.state {
        _ if session.is_asking() => Doing::Asking,
        State::Working => Doing::Working,
        State::Interrupted => Doing::Interrupted,
        State::Idle => Doing::Idle,
    }
}

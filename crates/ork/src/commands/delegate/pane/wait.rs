//! Waiting for the end of a turn in a pane, and passing on what happens there meanwhile.

use std::thread;
use std::time::{Duration, Instant};

use ork_delegation::{Change, Doing, Ending, Notice, Run, Sight, TurnWatch};
use ork_herdr::Shown;
use ork_home::Home;
use ork_mail::{Letter, Mail, ORK};
use ork_sessions::{Session, Sessions, State};

use crate::commands::mail;
use crate::environment::{self, Environment};
use crate::output;
use crate::texts;

/// How often to look at the session.
const PAUSE: Duration = Duration::from_millis(250);

pub(super) struct Wait<'a> {
    run: &'a mut Run,
    /// Who hears about it.
    caller: Option<&'a Session>,
    home: &'a Home,
    sessions: Sessions,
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
            let (is_there, session) = self.look();
            if let Some(session) = &session {
                self.take(session)?;
            }
            if let Some(reason) = self.run.credit_stop() {
                return Err(format!("{reason}; its session goes on in the pane"));
            }
            let sight = Sight {
                is_there,
                has_begun: message.map_or_else(
                    || session.as_ref().is_some_and(|it| it.started.is_some()),
                    |message| message.is_read(&mail),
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

    /// Whether the pane is there, and the open session in it.
    fn look(&self) -> (bool, Option<Session>) {
        let record = &self.run.record;
        let place = self.environment.herdr.as_ref();
        let place = place.zip(record.terminal.as_deref());
        let shown = place.and_then(|(context, terminal)| ork_herdr::look(context, terminal).ok());
        let known = record.order.session.as_ref();
        let id = match &shown {
            Some(Shown::Session(id)) => Some(id),
            _ => known,
        };
        let now = environment::now().as_secs();
        let session = id.and_then(|id| self.sessions.get(&record.order.harness, id, now));
        let is_there = match shown {
            Some(shown) => shown != Shown::Gone,
            // Without the core only the session tells. The core can also be about to start again.
            None => known.is_none() || session.is_some(),
        };
        (is_there, session)
    }

    /// Notes which session it is. One on another account is not what the user has allowed.
    fn take(&mut self, session: &Session) -> Result<(), String> {
        // It costs no more than that nobody can go on with it by its number.
        let _ = self.run.set_session(&session.id);
        let account = &self.run.record.order.account;
        if session.account == *account {
            return Ok(());
        }
        Err(format!(
            "its session is on the account of {} instead of {account}; its user should close the pane",
            session.account
        ))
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
        let sent = mail::pass_on(self.home, letter, caller.clone(), self.environment);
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

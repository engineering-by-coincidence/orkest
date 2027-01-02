//! ork hook: answer a harness, note what its session does, and hand over mail.

mod helpers;

use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use ork_harness::{Answer, Command, Event, Harness, Moment, Phase, SessionEvent};
use ork_home::Home;
use ork_mail::{Mail, Taken};
use ork_sessions::{Effort, Recorded, Session, Sessions, Sighting, State, SubAgent, SubAgents};

use self::helpers::{effort, first_files, join, populate, prepare_gate, turn_marker, welcome};
use crate::commands::{home, mail, note_route, worktree};
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::herdr;
use crate::texts::{self, Access};

type Step = (Moment, Option<String>, Option<String>, Option<Taken>);
pub(crate) type Outcome = (Option<Answer>, Option<Taken>);

struct Hook<'a> {
    harness: Harness,
    home: Home,
    sessions: Sessions,
    deadline: Instant,
    environment: &'a Environment,
}

/// Reads one event from standard input. No answer means that the harness carries on.
pub(crate) fn run(harness: Harness, environment: &Environment) -> Result<Outcome, Error> {
    let event = helpers::event(harness, environment)?;
    let deadline = Instant::now() + mail::FAVOUR;
    let (moment, text, title, taken) = match event {
        Event::Command(command) => return on_command(harness, &command, deadline, environment),
        // The agent that has it work is the one to deal with. Nobody else has to know it.
        Event::Session(_) if environment.is_worker => return Ok((None, None)),
        Event::Session(event) => {
            let ctx = Hook::new(harness, deadline, environment)?;
            if event.phase == Phase::Compacted {
                let is_open = event.from_window || ctx.has_open(&event.id);
                let is_told = is_open && event.agent == event.id;
                let text = is_told.then(|| texts::guide(ctx.access()));
                (Moment::Start, text, None, None)
            } else if event.agent == event.id {
                ctx.handle_own(&event)?
            } else {
                ctx.sync_sub_agent(&event)?;
                (Moment::Stop, None, None, None)
            }
        }
        Event::Other => return Ok((None, None)),
    };
    if moment != Moment::Stop
        && let Some(notice) = helpers::quiet_notice(environment, false)
    {
        // A pause may have arrived while we read mail. Return any unseen letters to the inbox.
        return Ok((
            harness.answer(moment, Some(&notice), title.as_deref()),
            None,
        ));
    }
    Ok((
        harness.answer(moment, text.as_deref(), title.as_deref()),
        taken,
    ))
}

/// Notes that an agent goes on with a command, and returns the mail that it reads on the way.
fn on_command(
    harness: Harness,
    command: &Command,
    deadline: Instant,
    environment: &Environment,
) -> Result<Outcome, Error> {
    prepare_gate(environment);
    let program = &environment.program;
    let answer = |letters: Option<&str>| harness.answer(Moment::Command, letters, None);
    let reason = helpers::yield_command(command, environment);
    if let Some(reason) = reason.or_else(|| helpers::misplaced(command, environment)) {
        return Ok((Some(Answer::Json(harness.refusal(&reason))), None));
    }
    if let Some(heavy) = ork_gate::heavy(&command.line, program) {
        if !environment.is_worker
            && let Ok(ctx) = Hook::new(harness, deadline, environment)
        {
            let _ = ctx.note_command(command);
        }
        return Ok((
            Some(Answer::Json(
                harness.refusal(&texts::refusal(&heavy, program)),
            )),
            None,
        ));
    }
    if environment.is_worker {
        return Ok((answer(None), None));
    }
    let ctx = Hook::new(harness, deadline, environment)?;
    if let Some(event) = command.session.as_ref().filter(|it| it.agent != it.id) {
        ctx.sync_sub_agent(event)?;
        return Ok((answer(None), None));
    }
    let (letters, taken) = if let Some(id) = &command.reader {
        ctx.read_on_command(id, command)?
    } else {
        // Its user has answered: a job in the background says nothing else before it ends.
        if harness == Harness::Kiro {
            ctx.note_command(command)?;
        }
        (None, None)
    };
    Ok((answer(letters.as_deref()), taken))
}

impl<'a> Hook<'a> {
    fn new(
        harness: Harness,
        deadline: Instant,
        environment: &'a Environment,
    ) -> Result<Self, Error> {
        let home = home(environment)?;
        let sessions = Sessions::new(home.root());
        Ok(Self {
            harness,
            home,
            sessions,
            deadline,
            environment,
        })
    }

    fn access(&self) -> Access<'a> {
        Access::of(self.harness, &self.environment.program)
    }

    fn has_open(&self, id: &str) -> bool {
        self.sessions
            .get(self.harness.name(), id, environment::now().as_secs())
            .is_some()
    }

    fn wait_reminder(&self, mailbox: &str) -> Option<String> {
        (self.harness == Harness::Kiro && !Mail::new(self.home.root()).is_waiting(mailbox))
            .then(|| texts::start_mail_wait(&self.environment.program))
    }

    /// The open session that an event of a shared server belongs to. Only its window opens it.
    fn window_session(&self, event: &SessionEvent) -> Option<Session> {
        if event.from_window {
            return None;
        }
        let limit = Instant::now() + Duration::from_millis(500);
        let wait = event.phase == Phase::Prompt && event.wait_for_window;
        loop {
            let now = environment::now().as_secs();
            if let Some(open) = self.sessions.get(self.harness.name(), &event.id, now) {
                return Some(open);
            }
            if !wait || Instant::now() >= limit {
                return None;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn after_step(&self, id: &str, changed: bool, gone: &[String]) {
        herdr::after_step(
            &self.home,
            &self.sessions,
            (self.harness.name(), id),
            (changed, gone),
            self.deadline,
            self.environment,
        );
    }

    fn sync_recorded(&self, recorded: &Recorded, force: bool, gone: &[String]) {
        herdr::sync_recorded(
            recorded,
            (force, gone),
            &self.home,
            &self.sessions,
            self.deadline,
            self.environment,
        );
    }

    fn goes_on_event(&self, id: &str, event: Option<&SessionEvent>) -> Result<bool, Error> {
        let (model, lev) = (
            event.and_then(|it| it.model.as_deref()),
            event.map_or(Effort::Unchanged, |it| effort(&it.effort)),
        );
        let now = environment::now().as_secs();
        self.sessions
            .goes_on(self.harness.name(), id, model, lev, now)
            .map_err(Error::Record)
    }

    /// Notes that an agent or a sub-agent runs a command, without reading mail.
    fn note_command(&self, command: &Command) -> Result<(), Error> {
        let Some(event) = &command.session else {
            return Ok(());
        };
        if event.agent != event.id {
            return self.sync_sub_agent(event);
        }
        let changed = self.goes_on_event(&event.id, Some(event))?;
        self.after_step(&event.id, changed, &[]);
        Ok(())
    }

    fn read_on_command(
        &self,
        id: &str,
        command: &Command,
    ) -> Result<(Option<String>, Option<Taken>), Error> {
        if command.session.as_ref().is_some_and(|it| !it.from_window) && !self.has_open(id) {
            return Ok((None, None));
        }
        let mailbox = ork_sessions::key(self.harness.name(), id);
        let changed = self.goes_on_event(id, command.session.as_ref())?;
        let gone = mail::catch_up(&self.home, &mailbox, self.deadline, self.environment);
        self.after_step(id, changed, &gone);
        // It has seen what it is about to mark as read. The next hook has the rest.
        if command
            .line
            .contains(&format!("{} mail ack", self.environment.program))
        {
            return Ok((None, None));
        }
        mail::take_letters(&self.home, &mailbox, self.access(), 0, |_| true)
    }

    /// Notes what a session does. Returns what its agent has to know, or the title for its session.
    ///
    /// Mail comes last, because a message that was taken from the mailbox has to be shown.
    fn handle_own(&self, event: &SessionEvent) -> Result<Step, Error> {
        let (name, id) = (self.harness.name(), &event.id[..]);
        let now = environment::now().as_secs();
        let nothing = (Moment::Stop, None, None, None);
        let lev = effort(&event.effort);
        match &event.phase {
            Phase::Opened { .. } | Phase::Ended { .. } if !event.from_window => Ok(nothing),
            // The user has the same session open in another window, and goes on there.
            Phase::Opened { .. } | Phase::Ended { .. }
                if self
                    .sessions
                    .is_elsewhere(name, id, self.environment.parent, now) =>
            {
                Ok(nothing)
            }
            Phase::SubagentStart | Phase::SubagentStop | Phase::Compacted => Ok(nothing),
            Phase::Question => {
                let model = event.model.as_deref();
                let changed = self.sessions.asks(name, id, model, lev, now);
                self.after_step(id, changed.map_err(Error::Record)?, &[]);
                Ok(nothing)
            }
            Phase::Step if self.harness == Harness::Kiro => self.on_after_tool(id, event),
            Phase::Step => {
                self.after_step(id, self.goes_on_event(id, Some(event))?, &[]);
                Ok(nothing)
            }
            Phase::Prompt => match self.record(event, State::Working)? {
                Some(recorded) => self.on_prompt(&recorded, event),
                None => Ok(nothing),
            },
            Phase::Stop { sub_agents } => {
                helpers::note_said(&self.home, self.harness, event, self.environment);
                let busy = sub_agents.as_ref().is_some_and(|it| !it.is_empty());
                let state = if busy { State::Working } else { State::Idle };
                match self.record(event, state)? {
                    Some(recorded) => self.on_stop(&recorded),
                    None => Ok(nothing),
                }
            }
            Phase::Opened { .. } => {
                let Some(recorded) = self.record(event, State::Idle)? else {
                    return Ok(nothing);
                };
                self.sync_recorded(&recorded, false, &[]);
                if recorded.is_new {
                    let files = populate(&recorded.session.directory, self.environment);
                    let _ = self.sessions.set_note(&recorded.session, files.as_deref());
                }
                Ok(nothing)
            }
            Phase::Failed | Phase::Interrupted => {
                let state = if event.phase == Phase::Failed {
                    helpers::note_said(&self.home, self.harness, event, self.environment);
                    State::Idle
                } else {
                    State::Interrupted
                };
                if let Some(recorded) = self.record(event, state)? {
                    self.sync_recorded(&recorded, false, &[]);
                }
                Ok(nothing)
            }
            Phase::Ended { is_clear: true } => {
                if self.sessions.clear(name, id, now).map_err(Error::Record)? {
                    self.after_step(id, true, &[]);
                }
                Ok(nothing)
            }
            Phase::Ended { is_clear: false } => {
                let target = (name, id);
                mail::end_session(
                    &self.home, &self.sessions, target, now, self.deadline, self.environment,
                )
                .map(|()| nothing)
            }
        }
    }

    fn on_after_tool(&self, id: &str, event: &SessionEvent) -> Result<Step, Error> {
        let now = environment::now().as_secs();
        let is_working = self
            .sessions
            .get(self.harness.name(), id, now)
            .is_some_and(|session| session.state == State::Working);
        if !is_working {
            return Ok((Moment::AfterTool, None, None, None));
        }
        let mailbox = ork_sessions::key(self.harness.name(), id);
        let changed = self.goes_on_event(id, Some(event))?;
        let gone = mail::catch_up(&self.home, &mailbox, self.deadline, self.environment);
        self.after_step(id, changed, &gone);
        let (letters, taken) =
            mail::take_letters(&self.home, &mailbox, self.access(), 0, |_| true)?;
        let text = letters.and_then(|letters| join([Some(letters), self.wait_reminder(&mailbox)]));
        Ok((Moment::AfterTool, text, None, taken))
    }

    fn record(&self, event: &SessionEvent, state: State) -> Result<Option<Recorded>, Error> {
        let prior = self.window_session(event);
        if prior.is_none() && !event.from_window {
            return Ok(None);
        }
        let sub_agents = match &event.phase {
            Phase::Opened { .. } => SubAgents::Clear,
            Phase::Prompt if !matches!(self.harness, Harness::ClaudeCode | Harness::OpenCode) => {
                SubAgents::NewTurn
            }
            Phase::Stop {
                sub_agents: Some(running),
            } => SubAgents::Retain(running),
            _ => SubAgents::Keep,
        };
        let places = self.environment.places();
        let of_window = |it: Session| (it.home, it.account, it.process);
        let here = || {
            let home = places.other(self.harness);
            let account = self.environment.harness_account(self.harness);
            (
                home.map(Path::to_path_buf),
                account,
                self.environment.parent,
            )
        };
        let (home_dir, account, process) = prior.map_or_else(here, of_window);
        let user_home = self.environment.user_home.as_deref();
        let lock = user_home.and_then(|h| self.harness.lock(h, &event.id));
        let seen = Sighting {
            harness: self.harness.name(),
            id: &event.id,
            home: home_dir,
            account,
            model: event.model.clone(),
            effort: effort(&event.effort),
            directory: event.directory.clone(),
            state,
            sub_agents,
            is_done: matches!(event.phase, Phase::Stop { .. }),
            is_clear: matches!(event.phase, Phase::Opened { is_clear: true, .. }),
            is_resume: matches!(event.phase, Phase::Opened { resumed: true, .. }),
            process,
            lock,
            turn_marker: turn_marker(self.harness, &event.id, self.environment),
            transcript: event.transcript.clone(),
        };
        mail::finish_handovers(&self.home, Some(self.deadline));
        let now = environment::now().as_secs();
        let mut open = None;
        let recorded = self
            .sessions
            .record_with(seen, now, |ended, at| {
                if open.is_none() {
                    open = self.sessions.open(now).ok();
                }
                let Some(open) = open.as_deref() else {
                    return false;
                };
                mail::notify_ended_with(
                    &self.home,
                    &self.sessions,
                    open,
                    (ended, at),
                    (None, Some(self.deadline)),
                    self.environment,
                )
            })
            .map_err(Error::Record)?;
        mail::finish_handovers(&self.home, Some(self.deadline));
        if event.from_window {
            note_route(&recorded.session, &self.sessions, self.environment);
        }
        Ok(Some(recorded))
    }

    fn sync_sub_agent(&self, event: &SessionEvent) -> Result<(), Error> {
        let (now, name) = (environment::now().as_secs(), self.harness.name());
        let stops = matches!(
            event.phase,
            Phase::SubagentStop
                | Phase::Stop { .. }
                | Phase::Failed
                | Phase::Interrupted
                | Phase::Ended { .. }
        );
        let recorded = if stops {
            self.sessions
                .sub_agent_stops(name, &event.id, &event.agent, now)
        } else {
            let is_asking = matches!(
                self.harness,
                Harness::ClaudeCode | Harness::OpenCode | Harness::Kiro
            ) && event.phase == Phase::Question;
            let agent = SubAgent {
                id: &event.agent,
                kind: event.agent_kind.as_deref(),
                is_asking,
            };
            self.sessions.sub_agent_works(name, &event.id, agent, now)
        };
        self.after_step(&event.id, recorded.map_err(Error::Record)?, &[]);
        Ok(())
    }

    /// Checks for mail when a turn ends, keeping the agent going or starting a fresh turn when needed.
    fn on_stop(&self, recorded: &Recorded) -> Result<Step, Error> {
        let mailbox = recorded.session.key();
        let (name, id) = (self.harness.name(), recorded.session.id.as_str());
        // It is idle before it looks for mail. A sender does the reverse, so one of the two always
        // notices the other.
        let gone = mail::catch_up(&self.home, &mailbox, self.deadline, self.environment);
        if !self.harness.can_keep_going(recorded.session.stops) {
            self.sync_recorded(recorded, false, &gone);
            mail::start_again(
                &self.home, &recorded.session, self.deadline, self.environment,
            )?;
            return Ok((Moment::Stop, None, None, None));
        }
        let (letters, taken) =
            mail::take_letters(&self.home, &mailbox, self.access(), 0, |it| !it.is_quiet)?;
        let now = environment::now().as_secs();
        let kept = letters.is_some() && self.sessions.keep_going(name, id, now).unwrap_or(false);
        self.sync_recorded(recorded, kept, &gone);
        Ok((Moment::Stop, letters, None, taken))
    }

    /// Copies missing worktree files on first sighting, or takes the note saved when the session opened.
    fn on_prompt(&self, recorded: &Recorded, event: &SessionEvent) -> Result<Step, Error> {
        super::gate::note_prompt(&self.home, &recorded.session);
        if recorded.has_started {
            helpers::note_session(&self.home, &recorded.session, self.environment);
            worktree::tidy_later(&self.home, &recorded.session.directory, self.environment);
        }
        // Only replace our own call sign. Leave native automatic titles and user titles alone.
        let session = &recorded.session;
        let title = if event.session_title.as_deref() == Some(session.name.as_str()) {
            self.sessions
                .get(&session.harness, &session.id, environment::now().as_secs())
                .and_then(|open| open.focus)
                .filter(|focus| *focus != session.name)
        } else {
            None
        };
        let (mailbox, access) = (recorded.session.key(), self.access());
        let gone = mail::catch_up(&self.home, &mailbox, self.deadline, self.environment);
        self.sync_recorded(recorded, true, &gone);
        let files = first_files(recorded, &self.sessions, self.environment);
        let welcome = if recorded.has_started {
            welcome(&recorded.session, &self.sessions, access)?
        } else {
            None
        };
        let guide = recorded.has_started.then(|| texts::guide(access));
        let wait = self.wait_reminder(&mailbox);
        let hint = helpers::prompt_hint(event, self.environment, self.deadline);
        let start = join([files, welcome, guide, hint]);
        let besides =
            start.as_ref().map_or(0, String::len) + wait.as_ref().map_or(0, |it| it.len() + 2);
        let (letters, taken) = mail::take_letters(&self.home, &mailbox, access, besides, |_| true)?;
        Ok((Moment::Prompt, join([start, letters, wait]), title, taken))
    }
}

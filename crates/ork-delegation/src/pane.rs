//! Runs whose agent works in a pane, in an ordinary session that goes on after them.
//!
//! Such a run lasts as long as someone waits for the end of a turn. The hooks of the session write down
//! what the agent says at the end of each turn, also when nobody waits any more.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::ops::Not;

use ork_home::{at, replace};
use serde::{Deserialize, Serialize};

use crate::credits::CreditStop;
use crate::{ANSWER, RECORD, Record, Run, RunError, Runs, hold, is_going_on};

/// How the turns of the agent ended. Each line is a JSON object.
const SAID: &str = "said.jsonl";

/// What came at the end of a turn.
#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Said {
    /// When, in seconds since 1970.
    pub at: u64,
    /// The last words of the agent, or why its turn failed.
    pub text: String,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub is_failure: bool,
}

impl Runs {
    /// Lets nobody else open a pane or begin a run as long as this is held.
    pub fn turn(&self) -> io::Result<File> {
        hold(&self.directory).map_err(|error| at(&self.directory, &error))
    }

    /// Writes down how a turn of a session, a harness and an id, has ended in this terminal. That belongs
    /// to the last run in that session. Without one there is nothing to do.
    pub fn note_said(&self, terminal: &str, session: (&str, &str), said: &Said) -> io::Result<()> {
        let Some(id) = self.meet(terminal, session) else {
            return Ok(());
        };
        let path = self.path(id).join(SAID);
        let file = OpenOptions::new().append(true).create(true).open(&path);
        let line = format!("{}\n", serde_json::to_string(said)?);
        let written = file.and_then(|mut file| file.write_all(line.as_bytes()));
        written.map_err(|error| at(&path, &error))
    }

    /// The last run whose agent works in this session, a harness and an id. As long as nobody knows the
    /// session of the last run in this terminal, that is the first one of its harness there.
    pub fn meet(&self, terminal: &str, (harness, id): (&str, &str)) -> Option<u32> {
        let mut ids = self.ids();
        ids.sort_unstable_by(|one, other| other.cmp(one));
        let records = ids.into_iter().filter_map(|id| self.find(id).ok());
        let records: Vec<Record> = records.filter(|it| it.order.pane).collect();
        let is_its = |it: &&Record| it.order.harness == harness;
        let known = |it: &&Record| it.order.session.as_deref() == Some(id);
        if let Some(record) = records.iter().filter(is_its).find(known) {
            return Some(record.id);
        }
        let mut there = records.iter();
        let last = there.find(|it| it.terminal.as_deref() == Some(terminal))?;
        let is_open = |it: &&Record| it.order.session.is_none();
        let record = Some(last).filter(is_its).filter(is_open)?;
        // Whoever waits for it finds that out alone, and nobody else may write its record meanwhile.
        let _ = self.set_session(record.id, id);
        Some(record.id)
    }

    /// How the turns of the agent have ended since a run began, the oldest first.
    pub fn said(&self, id: u32) -> Vec<Said> {
        let text = fs::read_to_string(self.path(id).join(SAID)).unwrap_or_default();
        let lines = text.lines();
        lines
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// Notes the session of a run that has ended before that was known.
    pub fn set_session(&self, id: u32, session: &str) -> Result<(), RunError> {
        let mut record = self.find(id)?;
        let directory = self.path(id);
        if is_going_on(&directory) {
            return Err(RunError::GoesOn(id));
        }
        record.order.session = Some(session.to_owned());
        let record = serde_json::to_vec_pretty(&record).map_err(|it| RunError::Look(it.into()))?;
        replace(&directory.join(RECORD), &record).map_err(RunError::Look)
    }
}

impl Run {
    /// Notes the terminal that the agent works in.
    pub fn set_terminal(&mut self, address: &str) -> io::Result<()> {
        self.record.terminal = Some(address.to_owned());
        self.save()
    }

    /// Notes the session of the agent.
    pub fn set_session(&mut self, id: &str) -> io::Result<()> {
        if self.record.order.session.as_deref() == Some(id) {
            return Ok(());
        }
        self.record.order.session = Some(id.to_owned());
        self.save()
    }

    /// Why nobody may wait for it any longer, if it spends credits or cannot be watched for that.
    pub fn credit_stop(&mut self) -> Option<&'static str> {
        let session = self.record.order.session.as_deref();
        let stop = self.credits_watch.as_mut()?.poll(session)?;
        Some(match stop {
            CreditStop::Spent => "it began to spend credits",
            CreditStop::NoLog => "could not read its quota or find a readable session log",
            CreditStop::NoLimits => {
                "could not read its quota, and its session log reported no rate limits"
            }
        })
    }

    /// Notes how the wait went. The answer matters more than the note, so a failure here is not
    /// reported. A turn can end without an answer that is known here.
    pub fn finish(&mut self, outcome: Result<Option<&str>, String>) {
        self.record.seconds = Some(self.begun.elapsed().as_secs());
        match outcome {
            Ok(Some(answer)) => {
                let _ = fs::write(self.directory.join(ANSWER), answer);
            }
            Ok(None) => {}
            Err(reason) => self.record.failure = Some(reason),
        }
        let _ = self.save();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::Said;
    use crate::{KEPT, Kind, Order, Record, Run, RunError, Runs};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    /// The runs of a home that is removed with this.
    struct Home(PathBuf, Runs);

    impl Home {
        fn new() -> Self {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("ork-pane-{}-{id}", std::process::id());
            let path = std::env::temp_dir().join(name);
            let runs = Runs::new(&path);
            Self(path, runs)
        }

        /// A run in a directory of its own.
        fn begin(&self, terminal: Option<&str>, session: Option<&str>) -> Run {
            let order = Order {
                kind: Kind::Run,
                harness: "codex".to_owned(),
                model: "m-1".to_owned(),
                effort: None,
                directory: NEXT.fetch_add(1, Ordering::Relaxed).to_string().into(),
                home: None,
                account: "/h/.codex".to_owned(),
                caller: None,
                after: None,
                session: session.map(str::to_owned),
                web: false,
                pane: terminal.is_some(),
            };
            let mut run = self
                .1
                .begin(order, 0, Path::to_path_buf, |_| false)
                .unwrap();
            if let Some(terminal) = terminal {
                run.set_terminal(terminal).unwrap();
            }
            run
        }

        fn say(&self, terminal: &str, session: (&str, &str), text: &str) {
            let said = Said {
                at: 7,
                text: text.to_owned(),
                is_failure: false,
            };
            self.1.note_said(terminal, session, &said).unwrap();
        }

        fn said(&self, id: u32) -> Vec<String> {
            let said = self.1.said(id).into_iter();
            said.map(|it| it.text).collect()
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_an_agent_says_belongs_to_the_last_run_in_its_pane() {
        let home = Home::new();
        let mut first = home.begin(Some("t7"), None);
        let other = home.begin(Some("t8"), None);
        // Nobody knows the session so far.
        home.say("t7", ("codex", "s-1"), "One.\n\nMore.");
        first.set_session("s-1").unwrap();
        first.finish(Ok(Some("One.")));
        drop(first);
        home.say("t7", ("codex", "s-1"), "Two.");
        let again = home.begin(Some("t7"), Some("s-1"));
        home.say("t7", ("codex", "s-1"), "Three.");
        assert_eq!(home.said(1), ["One.\n\nMore.", "Two."]);
        assert_eq!(home.said(other.record.id), Vec::<String>::new());
        assert_eq!(home.said(again.record.id), ["Three."]);
        assert_eq!(home.1.answer(1).as_deref(), Some("One."));
    }

    #[test]
    fn nobody_else_is_heard_in_the_name_of_that_agent() {
        let home = Home::new();
        let mut run = home.begin(Some("t7"), None);
        let _headless = home.begin(None, Some("s-1"));
        home.say("t7", ("claude-code", "s-1"), "Another harness.");
        home.say("t9", ("codex", "s-1"), "Another terminal.");
        run.set_session("s-1").unwrap();
        // Its user can clear the conversation or open another one, also while someone waits.
        home.say("t7", ("codex", "s-2"), "Another conversation.");
        run.finish(Err("its time was up".to_owned()));
        drop(run);
        home.say("t7", ("codex", "s-2"), "Another conversation, later.");
        assert_eq!(home.said(1), Vec::<String>::new());
        assert_eq!(home.said(2), Vec::<String>::new());
        // Its own one can be opened again elsewhere.
        home.say("t9", ("codex", "s-1"), "Mine.");
        assert_eq!(home.said(1), ["Mine."]);
    }

    #[test]
    fn the_first_session_in_a_pane_is_its_own_even_after_the_wait() {
        let home = Home::new();
        // Addresses are used again after a restart of Herdr.
        drop(home.begin(Some("t7"), None));
        let mut known = home.begin(Some("t7"), None);
        known.set_session("s-0").unwrap();
        drop(known);
        assert_eq!(home.1.meet("t7", ("codex", "s-1")), None);

        let run = home.begin(Some("t7"), None);
        let id = run.record.id;
        drop(run);
        assert_eq!(home.1.meet("t7", ("claude-code", "s-1")), None);
        assert_eq!(home.1.meet("t7", ("codex", "s-1")), Some(id));
        home.say("t7", ("codex", "s-2"), "The second one.");
        home.say("t7", ("codex", "s-1"), "The first one.");
        assert_eq!(home.said(id), ["The first one."]);
        let session = home.1.find(id).unwrap().order.session;
        assert_eq!(session.as_deref(), Some("s-1"));
    }

    #[test]
    fn a_run_is_kept_as_long_as_its_session_is_open() {
        let home = Home::new();
        for number in 0..KEPT {
            let mut run = home.begin(Some("t7"), None);
            run.set_session(&format!("s-{number}")).unwrap();
        }
        let order = home.1.find(1).unwrap().order;
        let order = Order {
            session: None,
            directory: "elsewhere".into(),
            ..order
        };
        let is_open = |it: &Record| it.order.session.as_deref() == Some("s-0");
        drop(
            home.1
                .begin(order.clone(), 0, Path::to_path_buf, is_open)
                .unwrap(),
        );
        assert!(home.1.find(1).is_ok());
        drop(
            home.1
                .begin(order, 0, Path::to_path_buf, |_| false)
                .unwrap(),
        );
        assert!(home.1.find(1).is_err());
    }

    #[test]
    fn a_session_can_become_known_after_the_wait() {
        let home = Home::new();
        let run = home.begin(Some("t7"), None);
        let id = run.record.id;
        let early = home.1.set_session(id, "s-1");
        assert!(matches!(early, Err(RunError::GoesOn(_))));
        drop(run);
        home.1.set_session(id, "s-1").unwrap();
        let record = home.1.find(id).unwrap();
        assert_eq!(record.order.session.as_deref(), Some("s-1"));
        assert_eq!(record.terminal.as_deref(), Some("t7"));
        assert!(record.order.pane);
    }
}

//! How a worker stands in one word and one line, for a list with several of them.

use ork_delegation::{Job, Mark, Overview, Row, State, Step, What};
use ork_sessions::caption;

use super::View;
use super::overview::Facts;
use super::text::{Line, Tone, cut};
use crate::age::span;

/// How long a worker is silent after a failed check until it counts as blocked, in seconds.
const SILENCE: u64 = 5 * 60;

/// How much of a command is shown, so that what became of it has room as well.
const COMMAND: usize = 60;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Badge {
    /// `working`, `waiting` or `blocked`.
    pub(crate) state: &'static str,
    /// What says most about it, or nothing.
    pub(crate) update: String,
}

impl View {
    /// How the worker stands at a time in seconds since 1970.
    pub(crate) fn badge(&self, now: u64) -> Badge {
        let (state, text) = self.standing_in_words(now);
        let update = Line::of(Tone::Plain, &caption(&text)).encode(false);
        Badge { state, update }
    }

    fn standing_in_words(&self, now: u64) -> (&'static str, String) {
        let Overview {
            state,
            blocker,
            latest,
            thought,
            ..
        } = &self.about;
        if let Some(blocker) = blocker {
            return ("blocked", blocker.text.clone());
        }
        if let State::Queued { command, reason } = state {
            let text = match reason.trim() {
                "" => format!("{} waits", cut(command, COMMAND)),
                reason => reason.to_owned(),
            };
            return ("waiting", text);
        }
        if *state == State::Working
            && let Some(command) = left_failed(self.story.rows(), now)
        {
            let text = format!("{} failed, and nothing since", cut(command, COMMAND));
            return ("blocked", text);
        }
        let facts = Facts {
            overview: &self.about,
            rows: self.story.rows(),
            started: self.started,
            now,
        };
        if let Some(time) = facts.quiet_for() {
            return ("working", format!("Nothing new for {}", span(time)));
        }
        let milestone = self.story.milestone().map(|it| match it.mark {
            Mark::Reported => it.text.clone(),
            Mark::Passed => format!("{} passed", cut(&it.text, COMMAND)),
            Mark::Failed => format!("{} failed", cut(&it.text, COMMAND)),
        });
        let words = latest.as_ref().or(thought.as_ref());
        let words = || words.map(|it| it.text.clone());
        ("working", milestone.or_else(words).unwrap_or_default())
    }
}

/// The check that failed, if the worker has said and done nothing since, for a while. A tool that it
/// uses may still run, so that is not silence.
fn left_failed(rows: &[Row], now: u64) -> Option<&str> {
    let heard = rows.last()?.to;
    // The CLI reports the failure of the check once more, as that of a tool.
    let mut rows = rows.iter().rev();
    let last = rows.find(|it| !matches!(it.what, What::Failed(_)))?;
    match &last.what {
        What::Job(Job {
            command,
            step: Step::Failed,
            ..
        }) if now.saturating_sub(heard) >= SILENCE => Some(command),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use ork_delegation::{Event, Job, Live, Seen, Standing, Step, What};

    use super::{SILENCE, View};

    fn said(text: &str) -> What {
        What::Said(text.to_owned())
    }

    fn job(command: &str, step: Step) -> What {
        What::Job(Job {
            pid: 7,
            command: command.to_owned(),
            check: 0,
            step,
        })
    }

    fn gate(step: Step) -> What {
        job("cargo test", step)
    }

    fn failed() -> What {
        What::Failed("exit 1".to_owned())
    }

    /// The badge after these events, one a second from 1 on, while the gate says why job 7 waits.
    fn badge(events: Vec<What>, reason: Option<&str>, now: u64) -> (&'static str, String) {
        let mut view = View::new("Fix it.".to_owned(), 0, Standing::GoesOn, None);
        let events = (1..).zip(events).map(|(at, what)| Event { at, what });
        let seen = Seen {
            events: events.collect(),
            ..Seen::default()
        };
        let live = reason.map(|reason| Live {
            pid: 7,
            waits_for: Some(reason.to_owned()),
        });
        view.hear(seen, Some(live.into_iter().collect()));
        let badge = view.badge(now);
        (badge.state, badge.update)
    }

    fn assert_badge(events: Vec<What>, state: &str, update: &str) {
        let seen = badge(events, None, 9);
        assert_eq!((seen.0, seen.1.as_str()), (state, update));
    }

    #[test]
    fn what_stops_a_worker_comes_before_what_it_reached_and_that_before_its_words() {
        assert_badge(vec![], "working", "");
        let thought = What::Thought("One part is left.".to_owned());
        assert_badge(vec![thought.clone()], "working", "One part is left.");
        assert_badge(vec![said("I look."), thought], "working", "I look.");
        assert_badge(
            vec![said("I look. Then more.")],
            "working",
            "I look. Then more.",
        );
        // How an earlier message began is no milestone.
        assert_badge(
            vec![said("I look."), said("I fix it.")],
            "working",
            "I fix it.",
        );
        let done = vec![said("Done: the parser"), said("Now the rest.")];
        assert_badge(done.clone(), "working", "the parser");
        let passed = vec![said("Done: the parser"), gate(Step::Passed)];
        assert_badge(passed, "working", "cargo test passed");
        let blocked = [done, vec![said("Blocked: no key")]].concat();
        assert_badge(blocked.clone(), "blocked", "no key");
        let queued = [blocked, vec![gate(Step::Queued)]].concat();
        assert_eq!(badge(queued, Some("busy"), 9), ("blocked", "no key".into()));
    }

    #[test]
    fn a_check_in_line_says_what_it_waits_for() {
        let queued = || vec![said("Done: the parser"), gate(Step::Queued)];
        let first = "vitest run in website runs first (it runs alone)";
        assert_eq!(badge(queued(), Some(first), 9), ("waiting", first.into()));
        let nothing = ("waiting", "cargo test waits".into());
        assert_eq!(badge(queued(), Some(" "), 9), nothing);
        // The gate knows nothing of it any more.
        assert_badge(queued(), "working", "the parser");
    }

    #[test]
    fn a_failed_check_blocks_a_worker_only_after_a_long_silence() {
        let events = |more: Vec<What>| [vec![gate(Step::Failed), failed()], more].concat();
        let failed = ("working", "cargo test failed".to_owned());
        assert_eq!(badge(events(vec![]), None, 1 + SILENCE), failed);
        let silent = "cargo test failed, and nothing since".to_owned();
        assert_eq!(
            badge(events(vec![]), None, 2 + SILENCE),
            ("blocked", silent)
        );
        // A tool may still run, and a worker that speaks is not stuck.
        for more in [What::Did("Bash make".into()), said("I see why.")] {
            let events = events(vec![more]);
            assert_eq!(badge(events.clone(), None, 2 + SILENCE), failed);
            let quiet = ("working", "Nothing new for 5m".to_owned());
            assert_eq!(badge(events, None, 9 + SILENCE), quiet);
        }
        let again = events(vec![gate(Step::Queued)]);
        let waiting = ("waiting", "busy".to_owned());
        assert_eq!(badge(again, Some("busy"), 9 + SILENCE), waiting);
    }

    #[test]
    fn a_line_is_short_and_cannot_command_a_terminal() {
        let (_, update) = badge(vec![said("a\x1b[2J\u{9b}b\nc")], None, 9);
        assert!(!update.contains(char::is_control), "{update:?}");
        let (_, update) = badge(vec![said(&"word ".repeat(50))], None, 9);
        assert_eq!(update.chars().count(), 100);
        let (_, update) = badge(vec![job(&"x ".repeat(90), Step::Passed)], None, 9);
        assert!(update.ends_with("… passed"), "{update}");
    }
}

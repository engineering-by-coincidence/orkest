//! Waiting for an agent that works in a pane: when its turn is over, and what the one who waits has to
//! hear before that.

use std::time::Duration;

/// How long an agent has to be idle before its turn is over. A hook with mail makes one go on that was
/// done, and it is idle for a moment in between.
const SETTLED: Duration = Duration::from_secs(1);

/// How long a question stands before anyone else hears about it. The automatic mode of a CLI can ask
/// and answer by itself.
const ASKING: Duration = Duration::from_secs(10);

/// How long an agent may take to begin with its task.
const BEGINNING: Duration = Duration::from_secs(30);

/// What the agent in a pane does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Doing {
    Working,
    /// It goes on once its user has answered.
    Asking,
    /// Its user has stopped it.
    Interrupted,
    Idle,
}

/// What can be seen of an agent in a pane at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Sight {
    /// False once the pane is gone.
    pub is_there: bool,
    /// True once the agent has read what it is to do.
    pub has_begun: bool,
    /// None while no session is open there.
    pub doing: Option<Doing>,
}

/// Something that the one who waits has to hear.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Change {
    /// The wait goes on.
    Notice(Notice),
    /// It is over.
    Over(Ending),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Notice {
    /// The agent has not begun. Its CLI may show a dialog.
    NotBegun,
    /// It has asked its user something, and that waits for an answer.
    Asks,
    Interrupted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ending {
    /// The agent has ended its turn.
    Done,
    /// The pane went away in the middle of it.
    Gone,
    /// The agent goes on, but nobody waits for it any longer.
    TimeUp,
}

/// Follows one turn of an agent in a pane. It reads no clock and no file, so it is told what is so.
#[derive(Debug)]
pub struct TurnWatch {
    limit: Duration,
    /// False when the agent may have something else to do first.
    begins_at_once: bool,
    idle: Spell,
    late: Spell,
    asking: Spell,
    interrupted: Spell,
}

/// Something that is so for a while.
#[derive(Debug, Default)]
struct Spell {
    since: Option<Duration>,
    is_told: bool,
}

impl TurnWatch {
    pub fn new(limit: Duration, begins_at_once: bool) -> Self {
        Self {
            limit,
            begins_at_once,
            idle: Spell::default(),
            late: Spell::default(),
            asking: Spell::default(),
            interrupted: Spell::default(),
        }
    }

    /// Takes in what is seen this long after the start, and says what is new because of it.
    pub fn see(&mut self, at: Duration, sight: Sight) -> Option<Change> {
        let Sight {
            is_there,
            has_begun,
            doing,
        } = sight;
        if !is_there {
            // Its user can close a pane as soon as the agent is done.
            let is_done = self.idle.since.is_some();
            let ending = if is_done { Ending::Done } else { Ending::Gone };
            return Some(Change::Over(ending));
        }
        // When its program ends, the session is gone a moment before the pane.
        let is_idle = has_begun && doing == Some(Doing::Idle);
        if doing.is_some() && self.idle.has_held(is_idle, at, SETTLED) {
            return Some(Change::Over(Ending::Done));
        }
        if at >= self.limit {
            return Some(Change::Over(Ending::TimeUp));
        }
        let is_late = self.begins_at_once && !has_begun;
        let is_interrupted = has_begun && doing == Some(Doing::Interrupted);
        let notice = if self.late.has_held(is_late, at, BEGINNING) {
            Notice::NotBegun
        } else if self
            .asking
            .has_held(doing == Some(Doing::Asking), at, ASKING)
        {
            Notice::Asks
        } else if self
            .interrupted
            .has_held(is_interrupted, at, Duration::ZERO)
        {
            Notice::Interrupted
        } else {
            return None;
        };
        Some(Change::Notice(notice))
    }
}

impl Spell {
    /// True once in each spell, when it has lasted this long.
    fn has_held(&mut self, is_so: bool, at: Duration, patience: Duration) -> bool {
        if !is_so {
            *self = Self::default();
            return false;
        }
        let since = *self.since.get_or_insert(at);
        let is_time = !self.is_told && at.saturating_sub(since) >= patience;
        self.is_told |= is_time;
        is_time
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{Change, Doing, Ending, Notice, Sight, TurnWatch};

    const NOBODY: Sight = Sight {
        is_there: true,
        has_begun: false,
        doing: None,
    };
    const GONE: Sight = Sight {
        is_there: false,
        ..NOBODY
    };

    fn at(doing: Doing) -> Sight {
        Sight {
            is_there: true,
            has_begun: true,
            doing: Some(doing),
        }
    }

    /// What is new at each tenth of a second, when things are as they are from that second on.
    fn news(limit: u64, begins_at_once: bool, story: &[(u64, Sight)]) -> Vec<(u64, Change)> {
        let mut watch = TurnWatch::new(Duration::from_secs(limit), begins_at_once);
        let mut news = Vec::new();
        for tenth in 0.. {
            let known = story.iter().rev().find(|(from, _)| from * 10 <= tenth);
            let (_, sight) = known.unwrap();
            let change = watch.see(Duration::from_millis(tenth * 100), *sight);
            news.extend(change.map(|it| (tenth, it)));
            if matches!(change, Some(Change::Over(_))) {
                return news;
            }
        }
        news
    }

    #[test]
    fn a_turn_is_over_when_the_agent_stays_idle() {
        let mut watch = TurnWatch::new(Duration::from_secs(60), true);
        let mut see = |tenth: u64, doing| watch.see(Duration::from_millis(tenth * 100), at(doing));
        // A hook has mail for it, so it goes on.
        for (tenth, doing) in [
            (0, Doing::Working),
            (50, Doing::Idle),
            (59, Doing::Idle),
            (60, Doing::Working),
            (80, Doing::Idle),
            (89, Doing::Idle),
        ] {
            assert_eq!(see(tenth, doing), None, "{tenth}");
        }
        assert_eq!(see(90, Doing::Idle), Some(Change::Over(Ending::Done)));
    }

    #[test]
    fn an_agent_that_has_not_read_its_task_is_not_done_with_it() {
        let opened = Sight {
            has_begun: false,
            ..at(Doing::Idle)
        };
        let story = [(0, opened), (5, at(Doing::Working)), (7, at(Doing::Idle))];
        let done = Change::Over(Ending::Done);
        assert_eq!(news(60, true, &story), [(80, done)]);
    }

    #[test]
    fn someone_hears_once_when_the_agent_does_not_begin() {
        let story = [(0, NOBODY), (50, at(Doing::Working)), (99, GONE)];
        let not_begun = Change::Notice(Notice::NotBegun);
        let gone = Change::Over(Ending::Gone);
        assert_eq!(news(3600, true, &story), [(300, not_begun), (990, gone)]);
        // One that has something else to do reads its mail later.
        assert_eq!(news(3600, false, &story), [(990, gone)]);
    }

    #[test]
    fn a_question_is_passed_on_once_when_it_stands_for_a_while() {
        let story = [
            (0, at(Doing::Working)),
            // The CLI answers this one itself.
            (10, at(Doing::Asking)),
            (19, at(Doing::Working)),
            (20, at(Doing::Asking)),
            (50, at(Doing::Working)),
            (60, at(Doing::Asking)),
            (75, GONE),
        ];
        let asks = Change::Notice(Notice::Asks);
        let gone = Change::Over(Ending::Gone);
        let expected = [(300, asks), (700, asks), (750, gone)];
        assert_eq!(news(3600, true, &story), expected);
    }

    #[test]
    fn an_interruption_is_passed_on_at_once_and_does_not_end_the_wait() {
        let story = [
            (0, at(Doing::Working)),
            (3, at(Doing::Interrupted)),
            (9, at(Doing::Working)),
            (12, at(Doing::Interrupted)),
            (15, at(Doing::Working)),
            (20, at(Doing::Idle)),
        ];
        let interrupted = Change::Notice(Notice::Interrupted);
        let done = Change::Over(Ending::Done);
        let expected = [(30, interrupted), (120, interrupted), (210, done)];
        assert_eq!(news(3600, true, &story), expected);
    }

    #[test]
    fn a_pane_that_is_closed_after_the_turn_still_has_its_answer() {
        let ended = Sight {
            has_begun: false,
            doing: None,
            is_there: true,
        };
        for (last, ending) in [(Doing::Idle, Ending::Done), (Doing::Working, Ending::Gone)] {
            let mut watch = TurnWatch::new(Duration::from_secs(60), true);
            for (tenth, sight) in [(0, at(Doing::Working)), (10, at(last)), (12, ended)] {
                assert_eq!(watch.see(Duration::from_millis(tenth * 100), sight), None);
            }
            let end = watch.see(Duration::from_millis(1300), GONE);
            assert_eq!(end, Some(Change::Over(ending)));
        }
    }

    #[test]
    fn the_limit_ends_the_wait_whatever_the_agent_does() {
        let time_up = Change::Over(Ending::TimeUp);
        for sight in [NOBODY, at(Doing::Working), at(Doing::Interrupted)] {
            let news = news(20, true, &[(0, sight)]);
            assert_eq!(news.last(), Some(&(200, time_up)), "{sight:?}");
        }
    }
}

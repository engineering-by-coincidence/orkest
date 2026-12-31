//! What an agent that works in a pane reads, and what the one who waits for it hears.

use ork_delegation::{Notice, Order, Record};
use ork_harness::Worker;
use ork_mail::LONGEST;
use ork_sessions::caption;

/// The first prompt of an agent in a pane.
pub(crate) fn pane_task(order: &Order, files: Option<&str>, text: &str, program: &str) -> String {
    let caller = order.caller.as_deref();
    let tells = Worker::from_name(&order.harness).is_some_and(Worker::tells_answers);
    let who = caller.map_or_else(
        || "Someone outside of any session, probably your user,".to_owned(),
        |name| format!("The agent {name}"),
    );
    let report = match caller {
        _ if tells => "The last message of your turn goes back as your report".to_owned(),
        Some(name) => format!(
            "When you are done, send your report with `{program} mail send {name} '...'`, in less \
             than {LONGEST} bytes"
        ),
        None => "End your turn with a report".to_owned(),
    };
    let later = caller.map_or_else(String::new, |name| {
        format!(" If {name} has more for you, it comes as mail.")
    });
    let files = files.map_or_else(String::new, |files| format!("{files}\n\n"));
    format!(
        "Task · {}\n\n{who} hands you the task below. You work in a pane that your user sees and can type \
         into. Ask your user only what you cannot decide yourself. Change files in this directory only. \
         Do not commit, push or switch branches unless the task says so. If something is refused, do not \
         look for a way around it. Other agents share this machine, so put `{program} gate --` in front \
         of a full test run or a build. {report}: what you changed, what you checked and how that went, \
         what you decided, and what is still open.{later}\n\n{files}{text}",
        caption(text)
    )
}

/// More bytes than these messages add to the text of someone.
pub(crate) const PANE_NOTE: usize = 200;

/// More work for the agent in a pane, which reads it as mail.
pub(crate) fn pane_more(order: &Order, text: &str, program: &str) -> String {
    let tells = Worker::from_name(&order.harness).is_some_and(Worker::tells_answers);
    match order.caller.as_deref() {
        _ if tells => format!(
            "{text}\n\n(The last message of your turn goes back by itself. Do not send it as mail too.)"
        ),
        Some(name) => {
            format!("{text}\n\n(Send your report with `{program} mail send {name} '...'`.)")
        }
        None => text.to_owned(),
    }
}

/// A hint for the agent in a pane while it works.
pub(crate) fn pane_hint(text: &str) -> String {
    format!("{text}\n\n(This is for what you do now. It needs no answer by mail.)")
}

/// Why nobody goes on with a run whose user has gone on with something else in its pane.
pub(crate) fn replaced(run: u32, other: &str, program: &str) -> String {
    format!(
        "{}\nto write to that one: {program} mail send {other} '...'",
        replaced_by(run, other)
    )
}

/// The same for the one who waits for it.
pub(crate) fn replaced_by(run: u32, other: &str) -> String {
    format!(
        "the pane shows another conversation than that of run {run}, and {other} is its session now; its user \
         has cleared the earlier one or left it"
    )
}

pub(crate) fn no_session(run: u32, terminal: &str) -> String {
    format!(
        "run {run} has no session so far\nits CLI may show a question in the pane {terminal}, and only its \
         user can answer that"
    )
}

pub(crate) fn closed(record: &Record, program: &str) -> String {
    let Record { id, order, .. } = record;
    let effort = order.effort.as_ref();
    let effort = effort.map_or_else(String::new, |effort| format!(" --effort {effort}"));
    format!(
        "run {id} worked in a pane, and its session is closed\nfor a new one: {program} run --pane --harness \
         {} --model {}{effort} '...'",
        order.harness, order.model
    )
}

/// Why nobody can wait for a session that is open outside of Herdr.
pub(crate) fn hidden(run: u32, name: &str, program: &str) -> String {
    format!(
        "no terminal of Herdr shows {name}, the session of run {run}, so its answer would be lost\nto write to \
         it without waiting: {program} mail send {name} '...'"
    )
}

/// Why a session does not get more work.
pub(crate) fn other_account(now: &str, allowed: &str) -> String {
    format!(
        "its session is on the account of {now} instead of {allowed}; its user should close the pane"
    )
}

/// Why an idle session is not told something in passing.
pub(crate) fn idle(run: u32, name: &str, command: &str) -> String {
    format!(
        "run {run} has ended and {name} is idle, so this would begin a new turn\nto have it do more: \
         {command} run --after {run} '...'"
    )
}

/// What someone hears about an agent in a pane while they wait for the end of its turn. Only the user of
/// that agent can do something about it.
pub(crate) fn pane_notice(notice: Notice, run: u32, terminal: &str) -> String {
    let what = match notice {
        Notice::NotBegun => {
            "has not begun with its task. Its CLI may show a question there, such as whether to trust \
             the folder, and only its user can answer that."
        }
        Notice::Asks => "has asked its user something there, and waits for the answer.",
        Notice::Interrupted => {
            "was interrupted by its user, and goes on when its user tells it something."
        }
    };
    format!(
        "Run {run}: the agent in the pane {terminal} {what} You still get its answer when its turn ends."
    )
}

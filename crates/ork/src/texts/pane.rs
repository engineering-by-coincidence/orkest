//! What an agent that works in a pane reads, and what the one who waits for it hears.

use ork_delegation::{Notice, Order};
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

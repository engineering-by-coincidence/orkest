//! ork run --pane: an agent that works beside the caller, in a session that goes on after its first turn.

mod endings;
mod further;
mod refusals;

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::harness::{agent, event, name, prompt, sessions, stop};
use crate::herdr::core::StandInCore;
use crate::support::{Invocation, Run, Running, Sandbox, wait_until};

/// A caller in a tab of Herdr, and stand-ins for the CLIs that it can open beside it.
struct Tab {
    core: StandInCore,
    sandbox: Sandbox,
}

/// The session of the caller and the terminal that it runs in.
const CALLER: &str = "s-0";
const PLACE: &str = "t1";

impl Tab {
    fn new() -> Self {
        let sandbox = Sandbox::new();
        let core = StandInCore::start(&sandbox);
        core.add_own_terminal(PLACE, Path::new("/"));
        core.set_label(PLACE, "herdr.space", "s1");
        core.set_label(PLACE, "herdr.tab", "w1");
        let tab = Self { core, sandbox };
        tab.caller_reads(&prompt("claude-code", CALLER, "/"));
        tab.install("codex", "codex", "");
        tab
    }

    /// A CLI that others only ask for its quota or to pass a text on, unless it is there for a task. Then it
    /// sends the events that a test wants, one after the other, as long as the test goes on.
    /// The first one is that it has read its prompt.
    fn install(&self, harness: &str, program: &str, first: &str) {
        let place = self.sandbox.path("");
        let script = format!(
            "[ \"$ORK_RUN\" = quota ] && exit 1\ncase \"$*\" in *'Task · '*) ;; *) exit;; esac\ncd '{}'\n{first}\nprintf '%s\\n' \"$@\" > words.new; /bin/mv words.new words\n\
             /usr/bin/env > variables\nn=1\nwhile [ -e words ] && [ ! -e end ]; do\n\
             if [ -e event-$n ]; then\n'{}' hook {harness} < event-$n > out.new\n\
             /bin/mv out.new out-$n; n=$((n + 1))\nfi\n/bin/sleep 0.02\ndone",
            place.display(),
            env!("CARGO_BIN_EXE_ork"),
        );
        self.sandbox.script(&format!("bin/{program}"), &script);
        self.write_event(1, &prompt(harness, "s-1", "/"));
    }

    fn write_event(&self, number: u32, event: &Value) {
        let new = self.sandbox.path("event.new");
        fs::write(&new, event.to_string()).expect("the event is written");
        fs::rename(new, self.sandbox.path(&format!("event-{number}"))).expect("the event is sent");
    }

    /// The agent in the pane sends an event. Returns what it reads because of that.
    fn sends(&self, number: u32, event: &Value) -> String {
        self.write_event(number, event);
        self.has_sent(number)
    }

    fn has_sent(&self, number: u32) -> String {
        let answer = self.sandbox.path(&format!("out-{number}"));
        wait_until("the hook of the agent", || answer.exists());
        fs::read_to_string(answer).expect("the hook has answered")
    }

    /// The agent ends its turn with these words.
    fn says(&self, number: u32, text: &str) -> String {
        let last = json!({ "last_assistant_message": text });
        self.sends(number, &event("Stop", "s-1", last))
    }

    /// The caller sends an event. Returns what it reads because of that.
    fn caller_reads(&self, event: &Value) -> String {
        let hook = self.sandbox.prepare(&["hook", "claude-code"]);
        let run = self.core.attach(hook, PLACE);
        let run = run.input(&event.to_string()).run();
        assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""));
        run.stdout
    }

    /// A command of the caller.
    fn prepare(&self, arguments: &[&str]) -> Invocation {
        let command = agent(&self.sandbox, "claude-code", CALLER, arguments);
        self.core.attach(command, PLACE)
    }

    fn ork(&self, arguments: &[&str]) -> Run {
        self.prepare(arguments).run()
    }

    /// Hands a task to an agent in a pane, and waits until that has read it.
    fn hand(&self, options: &[&str]) -> Running {
        self.hand_to("codex", options)
    }

    fn hand_to(&self, harness: &str, options: &[&str]) -> Running {
        let hand = ["run", "--pane", "--harness", harness, "--model", "m-1"];
        let run = self.prepare(&[&hand[..], options, &["Fix", "it."]].concat());
        let run = run.start();
        self.has_sent(1);
        run
    }

    /// What Herdr was told to start last.
    fn opened(&self) -> Value {
        let mut calls = self.core.calls().into_iter().rev();
        let call = calls.find(|(method, _)| method == "terminal.run");
        call.expect("a terminal was opened").1
    }

    fn words(&self) -> String {
        fs::read_to_string(self.sandbox.path("words")).expect("the agent was started")
    }

    /// The program in the pane ends, so the pane goes too.
    fn close(&self) {
        fs::write(self.sandbox.path("end"), "").expect("the end is written");
        wait_until("the end of the pane", || self.core.terminals().len() == 1);
    }

    fn is_open(&self) -> bool {
        sessions(&self.sandbox).iter().any(|it| it["id"] == "s-1")
    }
}

#[test]
fn an_agent_in_a_pane_answers_and_stays_there() {
    let tab = Tab::new();
    let caller = name(&tab.sandbox, CALLER);
    let run = tab.hand(&["--effort", "high"]);
    let opened = tab.opened();
    assert_eq!(opened["parent"], PLACE);
    for flag in ["rm", "no_notify", "outlive_parent"] {
        assert_eq!(opened[flag], true, "{flag}");
    }
    assert_eq!(
        opened["labels"],
        json!({
            "herdr.space": "s1",
            "herdr.tab": "w1",
            "ork.task": "1",
            "ork.harness": "codex",
            "ork.model": "m-1",
            "ork.effort": "high",
            "ork.focus": "Fix it.",
        })
    );
    let words = tab.words();
    let start = "--no-daemon\n--disable\napps\n--disable\nplugins\n--model\nm-1\n-c\nmodel_reasoning_effort=\"high\"\n--approve-for-me\n--\n\
                 Task · Fix it.\n\n";
    assert!(words.starts_with(start), "{words}");
    assert!(words.contains(&format!("The agent {caller} hands you the task")));
    assert!(words.ends_with("\n\nFix it.\n"), "{words}");

    tab.says(2, "ANSWER");
    let run = run.finish();
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), "ANSWER\n"));
    let notes: Vec<_> = run.stderr.lines().collect();
    assert!(notes[0].starts_with("run 1: codex m-1 with effort high, on the account of "));
    assert_eq!(notes[3], "it works in a pane of Herdr: t12");
    assert!(notes[4].starts_with("run 1 ended after "), "{}", notes[4]);
    assert_eq!(notes[5..], ["to go on with it: ork run --after 1 '...'"]);
    assert!(tab.is_open());
}

#[test]
fn an_agent_in_a_pane_is_no_worker_and_belongs_to_no_other_session() {
    let tab = Tab::new();
    let run = [
        "run", "--pane", "--harness", "codex", "--model", "m-1", "Fix it.",
    ];
    let home = tab.sandbox.path("other-codex");
    let run = tab
        .prepare(&run)
        .env("CODEX_HOME", &home)
        .env("ORK_GATE_HELD", "1");
    let run = run.start();
    tab.has_sent(1);
    let argv: Vec<_> = tab.opened()["argv"].as_array().unwrap().clone();
    let taken_away: Vec<_> = argv.windows(2).filter(|it| it[0] == "-u").collect();
    for name in [
        "CLAUDE_CODE_SESSION_ID", "CODEX_API_KEY", "ORK_RUN", "ORK_GATE_HELD",
    ] {
        assert!(
            taken_away.iter().any(|it| it[1] == name),
            "{name}: {argv:?}"
        );
    }
    let variables = fs::read_to_string(tab.sandbox.path("variables")).unwrap();
    let has = |line: &str| variables.lines().any(|it| it == line);
    assert!(
        has(&format!("CODEX_HOME={}", home.display())),
        "{variables}"
    );
    assert!(has(&format!(
        "ORK_HOME={}",
        tab.sandbox.ork_home().display()
    )));
    assert!(!variables.contains("ORK_RUN"), "{variables}");
    tab.says(2, "ANSWER");
    assert_eq!(run.finish().stdout, "ANSWER\n");
}

#[test]
fn an_agent_whose_harness_tells_no_answer_is_asked_to_send_it() {
    let tab = Tab::new();
    let caller = name(&tab.sandbox, CALLER);
    tab.install("antigravity", "agy", "");
    let hand = [
        "run", "--pane", "--harness", "antigravity", "--model", "m-1", "Fix it.",
    ];
    let run = tab.prepare(&hand).start();
    tab.has_sent(1);
    let report = format!("send your report with `ork mail send {caller} '...'`");
    assert!(tab.words().contains(&report), "{}", tab.words());
    tab.sends(2, &stop("antigravity", "s-1"));
    let run = run.finish();
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), ""));
    let note = format!("its report comes to {caller} by mail\nrun 1 ended after ");
    assert!(run.stderr.contains(&note), "{}", run.stderr);
}

#[test]
fn the_limit_ends_the_wait_and_not_the_session() {
    let tab = Tab::new();
    let run = tab.hand(&["--limit", "1s"]).finish();
    assert_eq!((run.code, run.stdout.as_str()), (Some(1), ""));
    let end = "its time was up, but its session goes on in the pane\nto go on with it: ork run --after 1 \
               '...'\n";
    assert!(run.stderr.ends_with(end), "{}", run.stderr);
    assert!(tab.is_open());
    // What it says later is not lost.
    tab.says(2, "LATE");
    let run = tab.ork(&["run", "follow", "1"]);
    assert!(run.stdout.contains(" ago:\n\nLATE\n"), "{}", run.stdout);
}

#[test]
fn an_agent_in_a_pane_can_go_on_with_something_else() {
    let tab = Tab::new();
    let caller = name(&tab.sandbox, CALLER);
    let first = tab.hand(&[]);
    tab.says(2, "ONE");
    assert_eq!(first.finish().stdout, "ONE\n");

    let again = tab.prepare(&["run", "--after", "1", "And", "the", "tests?"]);
    let again = again.start();
    let mail = tab.sandbox.ork_home().join("runs/2/record.json");
    wait_until("the second run", || {
        fs::read_to_string(&mail).is_ok_and(|it| it.contains("\"terminal\""))
    });
    // It is idle until it reads that, and this is not the end of the turn.
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let read = tab.sends(3, &prompt("codex", "s-1", "/"));
    assert!(read.contains("And the tests?"), "{read}");
    assert!(
        read.contains(&format!("{caller} (claude-code) wrote")),
        "{read}"
    );
    tab.says(4, "TWO");
    let again = again.finish();
    assert_eq!(
        (again.code, again.stdout.as_str()),
        (Some(0), "TWO\n"),
        "{}",
        again.stderr
    );
    assert_eq!(tab.core.spawned().len(), 1);
}

#[test]
fn an_agent_in_a_pane_gets_more_by_mail_while_it_works() {
    let tab = Tab::new();
    let run = tab.hand(&[]);
    let other = tab.ork(&["run", "--after", "1", "More."]);
    let refusal = "error: run 1 goes on with that at the moment\n\
                   to tell it something: ork run steer 1 '...'\n";
    assert_eq!((other.code, other.stderr.as_str()), (Some(1), refusal));

    let steer = tab.ork(&["run", "steer", "1", "Use", "tabs."]);
    let child = name(&tab.sandbox, "s-1");
    let told = format!("{child} is working, and reads this on the way");
    assert_eq!(steer.code, Some(0));
    assert!(steer.stderr.starts_with(&told), "{}", steer.stderr);
    // The mail keeps it going, so its turn is not over.
    let hint = tab.says(2, "ONE");
    assert!(hint.contains("Use tabs."), "{hint}");
    assert!(hint.contains("It needs no answer by mail."), "{hint}");
    assert!(!hint.contains("To answer,"), "{hint}");
    std::thread::sleep(std::time::Duration::from_millis(1500));
    tab.says(3, "TWO");
    let run = run.finish();
    assert_eq!((run.code, run.stdout.as_str()), (Some(0), "ONE\n\nTWO\n"));
}

#[test]
fn whoever_follows_an_agent_in_a_pane_hears_where_it_is_and_what_it_said() {
    let tab = Tab::new();
    let run = tab.hand(&[]);
    let child = name(&tab.sandbox, "s-1");
    let look = tab.ork(&["run", "follow", "1"]);
    assert_eq!(look.code, Some(0));
    assert!(look.stdout.starts_with("it was told:\n\nTask · Fix it."));
    let place = format!("run 1 is {child} in the pane t12, working for ");
    assert!(look.stderr.starts_with(&place), "{}", look.stderr);
    assert!(
        look.stderr
            .ends_with("\nto tell it something: ork run steer 1 '...'\n")
    );
    // It is listed as the session that it is, and not as a worker besides.
    wait_until("the run to know its session", || {
        let status = tab.ork(&["status", "--json"]).stdout;
        let status: Value = serde_json::from_str(&status).unwrap();
        status["runs"] == json!([])
    });
    assert!(tab.is_open());

    tab.says(2, "ANSWER");
    assert_eq!(run.finish().code, Some(0));
    let look = tab.ork(&["run", "follow", "1"]);
    assert!(
        look.stdout.ends_with(" ago:\n\nANSWER\n"),
        "{}",
        look.stdout
    );
    assert!(
        look.stderr
            .ends_with("\nto go on with it: ork run --after 1 '...'\n")
    );
    let look = tab.ork(&["run", "follow", "1", "--json"]);
    let report: Value = serde_json::from_str(&look.stdout).unwrap();
    assert_eq!(
        [
            &report["answer"], &report["session"], &report["terminal"], &report["pane"]
        ],
        [&json!("ANSWER"), &json!("s-1"), &json!("t12"), &json!(true)]
    );
}

#[test]
fn the_caller_hears_when_the_user_interrupts_or_has_to_answer() {
    let tab = Tab::new();
    let run = tab.hand(&[]);
    let child = name(&tab.sandbox, "s-1");
    let step = event("PostToolUse", CALLER, Value::Null);
    let shell = crate::harness::command("claude-code", CALLER, "ls");
    tab.sends(2, &event("Interrupt", "s-1", Value::Null));
    let mut letters = String::new();
    let mut hears = |words: &str| {
        wait_until(words, || {
            letters = tab.caller_reads(&shell);
            letters.contains(words)
        });
        assert!(
            letters.contains(&format!("{child} (codex) wrote")),
            "{letters}"
        );
    };
    hears("Run 1: the agent in the pane t12 was interrupted by its user");
    tab.sends(3, &prompt("codex", "s-1", "/"));
    tab.sends(4, &event("PermissionRequest", "s-1", Value::Null));
    // A question that the CLI answers by itself is nobody else's concern.
    std::thread::sleep(std::time::Duration::from_secs(5));
    assert_eq!(tab.caller_reads(&step), "");
    hears("Run 1: the agent in the pane t12 has asked its user something there");
    tab.sends(5, &event("PostToolUse", "s-1", Value::Null));
    tab.says(6, "ANSWER");
    let run = run.finish();
    assert_eq!(run.stdout, "ANSWER\n");
    assert_eq!(run.stderr.matches("Run 1: ").count(), 2, "{}", run.stderr);
}

#[test]
fn a_third_agent_goes_to_another_tab() {
    let tab = Tab::new();
    for terminal in ["t5", "t6"] {
        tab.core.add_terminal(terminal, None, Path::new("/"), None);
        for (key, value) in [
            ("herdr.space", "s1"),
            ("herdr.tab", "w1"),
            ("ork.task", "9"),
        ] {
            tab.core.set_label(terminal, key, value);
        }
    }
    let run = tab.hand(&[]);
    assert_eq!(tab.opened()["labels"]["herdr.tab"], "w1-agents-1");
    tab.says(2, "ANSWER");
    assert_eq!(run.finish().code, Some(0));
}

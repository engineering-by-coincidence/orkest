//! Unit tests for terminal selection, diffing, nested turns, resume cleanup, and workers.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

mod pane;

use crate::rpc::{Core, Exchange, Status, Terminal};
use crate::{Context, SessionLabels, WorkerTerminal, clear_many_on, clear_on, spawn_on, sync_on};

#[derive(Default)]
struct FakeCore {
    terminals: Vec<Terminal>,
    calls: Vec<(String, Value)>,
}

impl FakeCore {
    fn add(&mut self, address: &str, pid: u32, cwd: &str, app: Option<&str>) {
        self.terminals.push(Terminal {
            address: address.to_owned(),
            cwd: PathBuf::from(cwd),
            pid: Some(pid),
            state: "live".to_owned(),
            labels: BTreeMap::new(),
            status: app.map(|app| Status {
                app: Some(app.to_owned()),
                state: "working".to_owned(),
            }),
            parent: None,
        });
    }

    fn labels(&self, address: &str) -> BTreeMap<String, String> {
        self.terminals
            .iter()
            .find(|it| it.address == address)
            .map_or_default(|it| it.labels.clone())
    }
}

impl Exchange for &mut FakeCore {
    fn ask(&mut self, method: &str, params: Value) -> io::Result<Value> {
        self.calls.push((method.to_owned(), params.clone()));
        match method {
            "terminal.get" => {
                let target = params["terminal"].as_str().unwrap_or_default();
                let found = self.terminals.iter().find(|it| it.address == target);
                let found = found.ok_or_else(|| io::Error::other("not_found"))?;
                Ok(terminal_json(found))
            }
            "terminal.list" => {
                let list: Vec<_> = self
                    .terminals
                    .iter()
                    .filter(|it| it.state != "finished")
                    .map(terminal_json)
                    .collect();
                Ok(json!({ "terminals": list }))
            }
            "terminal.label" => {
                let target = params["terminal"].as_str().unwrap_or_default();
                let terminal = self
                    .terminals
                    .iter_mut()
                    .find(|it| it.address == target)
                    .ok_or_else(|| io::Error::other("not_found"))?;
                apply_label_patch(&mut terminal.labels, &params["labels"]);
                Ok(terminal_json(terminal))
            }
            "terminal.run" => {
                let address = format!("t{}", self.terminals.len() + 1);
                let mut labels = BTreeMap::new();
                for (key, value) in params["labels"].as_object().unwrap() {
                    labels.insert(key.clone(), value.as_str().unwrap().to_owned());
                }
                let created = Terminal {
                    address,
                    cwd: PathBuf::from(params["cwd"].as_str().unwrap_or("/")),
                    pid: Some(9000),
                    state: "live".to_owned(),
                    labels,
                    status: None,
                    parent: params["parent"].as_str().map(str::to_owned),
                };
                let reply = terminal_json(&created);
                self.terminals.push(created);
                Ok(reply)
            }
            _ => Err(io::Error::other("unknown method")),
        }
    }
}

fn apply_label_patch(labels: &mut BTreeMap<String, String>, patch: &Value) {
    for (key, value) in patch.as_object().unwrap() {
        let text = value.as_str().unwrap();
        if text.is_empty() {
            labels.remove(key);
        } else {
            labels.insert(key.clone(), text.to_owned());
        }
    }
}

fn terminal_json(terminal: &Terminal) -> Value {
    json!({
        "address": terminal.address,
        "cwd": terminal.cwd,
        "pid": terminal.pid,
        "state": terminal.state,
        "labels": terminal.labels,
        "parent": terminal.parent,
        "status": terminal.status.as_ref().map(|status| json!({
            "app": status.app,
            "state": status.state,
        })),
    })
}

fn context(terminal: &str, sid: u32) -> Context {
    Context {
        terminal: terminal.to_owned(),
        socket: PathBuf::from("/tmp/hc.sock"),
        process_session: Some(sid),
    }
}

fn sample<'a>() -> SessionLabels<'a> {
    SessionLabels {
        id: "s-1",
        replaced: None,
        name: "strorbel-app-04",
        harness: "claude-code",
        model: Some("claude-opus-4-7"),
        effort: None,
        state: "working",
        agents: 0,
        focus: None,
        quota: None,
        directory: Path::new("/work"),
    }
}

/// True when a terminal carries the session. This core always answers.
fn synced(
    core: &mut Core<&mut FakeCore>,
    context: &Context,
    session: &SessionLabels<'_>,
    is_open: &impl Fn(&str) -> bool,
    is_working: &impl Fn(&str) -> bool,
) -> bool {
    sync_on(core, context, session, is_open, is_working).unwrap()
}

#[test]
fn only_changed_labels_are_sent_and_unknown_ones_are_removed() {
    let mut fake = FakeCore::default();
    fake.add("t1", 100, "/work", None);
    fake.terminals[0]
        .labels
        .insert("user.tag".into(), "keep".into());

    let ctx = context("t1", 100);
    let mut session = sample();
    assert!(synced(
        &mut Core::with_transport(&mut fake),
        &ctx,
        &session,
        &|_| false,
        &|_| false,
    ));
    let label_calls: Vec<_> = fake
        .calls
        .iter()
        .filter(|(method, _)| method == "terminal.label")
        .collect();
    assert_eq!(label_calls.len(), 1);
    assert_eq!(
        label_calls[0].1["labels"],
        json!({
            "ork.session": "s-1",
            "ork.name": "strorbel-app-04",
            "ork.harness": "claude-code",
            "ork.model": "claude-opus-4-7",
            "ork.state": "working",
        })
    );

    // Identical state sends no terminal.label request at all.
    fake.calls.clear();
    assert!(synced(
        &mut Core::with_transport(&mut fake),
        &ctx,
        &session,
        &|_| false,
        &|_| false,
    ));
    assert!(fake.calls.iter().all(|(m, _)| m != "terminal.label"));

    // Adding focus, sub-agents and quota sends only those; clearing them sends empty strings.
    session.focus = Some("fixing parser");
    session.agents = 2;
    session.quota =
        Some(r#"{"read":100,"windows":[{"name":"5h","minutes":300,"left":80.0,"resets":500}]}"#);
    synced(
        &mut Core::with_transport(&mut fake),
        &ctx,
        &session,
        &|_| false,
        &|_| false,
    );
    assert_eq!(
        fake.calls.last().unwrap().1["labels"],
        json!({
            "ork.agents": "2",
            "ork.focus": "fixing parser",
            "ork.quota": r#"{"read":100,"windows":[{"name":"5h","minutes":300,"left":80.0,"resets":500}]}"#,
        })
    );

    session.focus = None;
    session.agents = 0;
    session.quota = None;
    synced(
        &mut Core::with_transport(&mut fake),
        &ctx,
        &session,
        &|_| false,
        &|_| false,
    );
    assert_eq!(
        fake.calls.last().unwrap().1["labels"],
        json!({ "ork.agents": "", "ork.focus": "", "ork.quota": "" })
    );
    assert_eq!(fake.labels("t1").get("user.tag").unwrap(), "keep");

    // Ending removes all remaining ork.* session labels and keeps user.tag.
    clear_on(&mut Core::with_transport(&mut fake), &ctx, "s-1");
    assert_eq!(
        fake.labels("t1"),
        BTreeMap::from([("user.tag".into(), "keep".into())])
    );
}

#[test]
fn codex_shared_server_matches_unique_window_and_skips_ambiguous_ones() {
    let mut fake = FakeCore::default();
    fake.add("t1", 101, "/work", Some("codex"));
    fake.add("t2", 102, "/work", Some("codex"));
    // Shared daemon has sid 999, while HC_TERMINAL_ID is t1 from the first window.
    let ctx = context("t1", 999);
    let mut first = sample();
    first.harness = "codex";

    // Two unlabeled codex windows in /work -> ambiguous, take none.
    assert!(!synced(
        &mut Core::with_transport(&mut fake),
        &ctx,
        &first,
        &|_| false,
        &|_| false,
    ));
    assert!(fake.labels("t1").is_empty() && fake.labels("t2").is_empty());

    // Move t2 to /other -> t1 is now unique in /work.
    fake.terminals[1].cwd = PathBuf::from("/other");
    assert!(synced(
        &mut Core::with_transport(&mut fake),
        &ctx,
        &first,
        &|id| id == "s-1",
        &|_| false,
    ));
    assert_eq!(fake.labels("t1").get("ork.session").unwrap(), "s-1");

    // Now move t2 back to /work: because t1's s-1 is still open, t2 is the unique free window.
    fake.terminals[1].cwd = PathBuf::from("/work");
    let mut second = sample();
    second.id = "s-2";
    second.name = "blarf-app-09";
    second.harness = "codex";
    assert!(synced(
        &mut Core::with_transport(&mut fake),
        &ctx,
        &second,
        &|id| id == "s-1" || id == "s-2",
        &|_| false,
    ));
    assert_eq!(fake.labels("t2").get("ork.session").unwrap(), "s-2");

    // Across `/clear` on t1 (with another free Codex window t3 in /work), `replaced` picks t1.
    fake.add("t3", 103, "/work", Some("codex"));
    let mut cleared = sample();
    cleared.id = "s-1-cleared";
    cleared.replaced = Some("s-1");
    cleared.harness = "codex";
    assert!(synced(
        &mut Core::with_transport(&mut fake),
        &ctx,
        &cleared,
        &|id| id == "s-1-cleared" || id == "s-2",
        &|_| false,
    ));
    assert_eq!(fake.labels("t1").get("ork.session").unwrap(), "s-1-cleared");
    assert!(fake.labels("t3").is_empty());
}

#[test]
fn clear_many_skips_empty_lists_and_batches_multiple_gone_sessions_in_one_listing() {
    let mut fake = FakeCore::default();
    fake.add("t1", 100, "/work", None);
    fake.add("t2", 200, "/work", None);
    fake.add("t3", 300, "/work", None);

    for (index, id) in [(0, "dead-1"), (1, "live"), (2, "dead-2")] {
        let mut session = sample();
        session.id = id;
        let sid = u32::try_from((index + 1) * 100).unwrap();
        let addr = format!("t{}", index + 1);
        synced(
            &mut Core::with_transport(&mut fake),
            &context(&addr, sid),
            &session,
            &|_| true,
            &|_| false,
        );
    }
    fake.terminals[2]
        .labels
        .insert("user.tag".into(), "keep".into());
    fake.calls.clear();

    // Empty list touches nothing.
    let ctx = context("t1", 100);
    clear_many_on(&mut Core::with_transport(&mut fake), &ctx, &[]);
    assert_eq!(fake.calls, [] as [(String, Value); 0]);

    // Batch clear clears t1 via terminal.get and t3 via one terminal.list, leaving live t2 alone.
    clear_many_on(
        &mut Core::with_transport(&mut fake),
        &ctx,
        &["dead-1", "dead-2", "never-labeled"],
    );
    let list_calls = fake
        .calls
        .iter()
        .filter(|(method, _)| method == "terminal.list")
        .count();
    assert_eq!(list_calls, 1);
    assert!(fake.labels("t1").is_empty());
    assert_eq!(fake.labels("t2").get("ork.session").unwrap(), "live");
    assert_eq!(
        fake.labels("t3"),
        BTreeMap::from([("user.tag".into(), "keep".into())])
    );
}

#[test]
fn nested_turn_leaves_outer_working_session_alone_and_resume_clears_former_terminal() {
    let mut fake = FakeCore::default();
    fake.add("t1", 100, "/work", None);
    fake.add("t2", 200, "/work", None);

    let outer = sample();
    synced(
        &mut Core::with_transport(&mut fake),
        &context("t1", 100),
        &outer,
        &|id| id == "s-1",
        &|id| id == "s-1",
    );

    let mut inner = sample();
    inner.id = "s-inner";
    inner.name = "inner-01";
    assert!(!synced(
        &mut Core::with_transport(&mut fake),
        &context("t1", 100),
        &inner,
        &|_| true,
        &|id| id == "s-1",
    ));
    assert_eq!(fake.labels("t1").get("ork.session").unwrap(), "s-1");
    // Inner ending must not wipe outer's labels either.
    clear_on(
        &mut Core::with_transport(&mut fake),
        &context("t1", 100),
        "s-inner",
    );
    assert_eq!(fake.labels("t1").get("ork.session").unwrap(), "s-1");

    // Resuming s-1 in t2 clears s-1's labels from t1.
    assert!(synced(
        &mut Core::with_transport(&mut fake),
        &context("t2", 200),
        &outer,
        &|id| id == "s-1",
        &|_| false,
    ));
    assert!(fake.labels("t1").is_empty());
    assert_eq!(fake.labels("t2").get("ork.session").unwrap(), "s-1");
}

#[test]
fn worker_terminal_nests_under_calling_session_or_env_terminal() {
    let mut fake = FakeCore::default();
    fake.add("t1", 101, "/work", Some("codex"));
    fake.add("t2", 102, "/work", Some("codex"));
    fake.terminals[1]
        .labels
        .insert("ork.session".into(), "s-2".into());

    let argv = vec!["/bin/ork".into(), "run".into(), "follow".into(), "7".into()];
    let worker = WorkerTerminal {
        run: 7,
        harness: "codex",
        model: "gpt-5.4",
        effort: Some("high"),
        focus: "Fix the parser",
        directory: Path::new("/work"),
        argv: &argv,
        env: BTreeMap::from([("ORK_HOME".into(), "/state".into())]),
    };
    spawn_on(
        &mut Core::with_transport(&mut fake),
        &context("t1", 999),
        Some("s-2"),
        &worker,
    );
    let (_, params) = fake
        .calls
        .iter()
        .find(|(method, _)| method == "terminal.run")
        .unwrap();
    assert_eq!(params["parent"], "t2");
    assert_eq!(params["rm"], true);
    assert_eq!(params["no_notify"], true);
    assert_eq!(params["outlive_parent"], false);
    assert_eq!(params["argv"], json!(["/bin/ork", "run", "follow", "7"]));
    assert_eq!(
        params["labels"],
        json!({
            "ork.run": "7",
            "ork.harness": "codex",
            "ork.model": "gpt-5.4",
            "ork.effort": "high",
            "ork.state": "working",
            "ork.focus": "Fix the parser",
        })
    );
}

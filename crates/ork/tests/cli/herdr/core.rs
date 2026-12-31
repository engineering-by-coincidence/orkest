//! A stand-in for `herdr-core` on a Unix domain socket inside a test `Sandbox`.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rustix::process::getsid;
use serde_json::{Map, Value, json};

use crate::support::{Invocation, Sandbox};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TerminalRecord {
    pub(crate) address: String,
    pub(crate) pid: Option<u32>,
    pub(crate) cwd: PathBuf,
    pub(crate) state: String,
    pub(crate) app: Option<String>,
    pub(crate) labels: BTreeMap<String, String>,
    pub(crate) parent: Option<String>,
    pub(crate) rm: bool,
    pub(crate) notify: bool,
    pub(crate) argv: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SpawnedFollower {
    pub(crate) address: String,
    pub(crate) parent: Option<String>,
    pub(crate) rm: bool,
    pub(crate) no_notify: bool,
    pub(crate) argv: Vec<String>,
    pub(crate) labels: BTreeMap<String, String>,
}

#[derive(Default)]
struct State {
    terminals: Vec<TerminalRecord>,
    calls: Vec<(String, Value)>,
    label_patches: Vec<(String, BTreeMap<String, String>)>,
    spawned: Vec<SpawnedFollower>,
    follower_outputs: Vec<String>,
    next_id: usize,
    refuses_to_run: bool,
}

#[derive(Clone)]
struct Env {
    socket_path: PathBuf,
    user_home: PathBuf,
    bin_path: PathBuf,
}

pub(crate) struct StandInCore {
    socket: PathBuf,
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    held_connections: Arc<Mutex<Vec<UnixStream>>>,
    acceptor: Option<JoinHandle<()>>,
}

static NEXT_SOCKET: AtomicU32 = AtomicU32::new(0);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl StandInCore {
    pub(crate) fn start(sandbox: &Sandbox) -> Self {
        Self::launch(sandbox, false)
    }

    /// Binds a socket and accepts clients without ever replying.
    pub(crate) fn silent(sandbox: &Sandbox) -> Self {
        Self::launch(sandbox, true)
    }

    fn launch(sandbox: &Sandbox, silent: bool) -> Self {
        let index = NEXT_SOCKET.fetch_add(1, Ordering::Relaxed);
        let socket = sandbox.path(&format!("hc-{index}.sock"));
        let listener = UnixListener::bind(&socket).expect("the test socket binds");
        listener
            .set_nonblocking(true)
            .expect("nonblocking mode works");
        let state = Arc::new(Mutex::new(State::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let held_connections = Arc::new(Mutex::new(Vec::new()));
        let env = Env {
            socket_path: socket.clone(),
            user_home: sandbox.user_home(),
            bin_path: sandbox.path("bin"),
        };
        let acceptor = {
            let state = Arc::clone(&state);
            let stop = Arc::clone(&stop);
            let held = Arc::clone(&held_connections);
            thread::spawn(move || accept_loop(&listener, &state, &stop, &held, silent, &env))
        };
        Self {
            socket,
            state,
            stop,
            held_connections,
            acceptor: Some(acceptor),
        }
    }

    pub(crate) fn socket(&self) -> &Path {
        &self.socket
    }

    /// Adds a live terminal belonging to this test process's POSIX session (`getsid`).
    pub(crate) fn add_own_terminal(&self, address: &str, cwd: &Path) {
        self.add_terminal(address, Some(own_session_id()), cwd, None);
    }

    /// Adds a live terminal with a custom `pid` and optional OSC 7501 `status.app`.
    pub(crate) fn add_terminal(
        &self,
        address: &str,
        pid: Option<u32>,
        cwd: &Path,
        app: Option<&str>,
    ) {
        let mut state = lock(&self.state);
        state.next_id = state.next_id.max(state.terminals.len() + 1);
        state.terminals.push(TerminalRecord {
            address: address.to_owned(),
            pid,
            cwd: cwd.to_path_buf(),
            state: "live".to_owned(),
            app: app.map(str::to_owned),
            labels: BTreeMap::new(),
            parent: None,
            rm: false,
            notify: false,
            argv: Vec::new(),
        });
    }

    pub(crate) fn set_label(&self, address: &str, key: &str, value: &str) {
        let mut state = lock(&self.state);
        let terminal = state
            .terminals
            .iter_mut()
            .find(|it| it.address == address)
            .expect("the terminal exists");
        terminal.labels.insert(key.to_owned(), value.to_owned());
    }

    pub(crate) fn labels(&self, address: &str) -> BTreeMap<String, String> {
        lock(&self.state)
            .terminals
            .iter()
            .find(|it| it.address == address)
            .map_or_default(|it| it.labels.clone())
    }

    pub(crate) fn terminals(&self) -> Vec<TerminalRecord> {
        lock(&self.state).terminals.clone()
    }

    pub(crate) fn calls(&self) -> Vec<(String, Value)> {
        lock(&self.state).calls.clone()
    }

    /// How many clients a silent core has had.
    pub(super) fn held(&self) -> usize {
        lock(&self.held_connections).len()
    }

    pub(crate) fn clear_calls(&self) {
        let mut state = lock(&self.state);
        state.calls.clear();
        state.label_patches.clear();
    }

    pub(crate) fn label_patches(&self) -> Vec<(String, BTreeMap<String, String>)> {
        lock(&self.state).label_patches.clone()
    }

    pub(crate) fn spawned(&self) -> Vec<SpawnedFollower> {
        lock(&self.state).spawned.clone()
    }

    pub(crate) fn follower_outputs(&self) -> Vec<String> {
        lock(&self.state).follower_outputs.clone()
    }

    /// From now on it starts nothing.
    pub(crate) fn refuse_to_run(&self) {
        lock(&self.state).refuses_to_run = true;
    }

    /// Attaches `HC_TERMINAL_ID` and `HC_TERMINAL_SOCKET` to an invocation.
    pub(crate) fn attach(&self, invocation: Invocation, terminal: &str) -> Invocation {
        invocation
            .env("HC_TERMINAL_ID", terminal)
            .env("HC_TERMINAL_SOCKET", &self.socket)
    }
}

impl Drop for StandInCore {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        lock(&self.held_connections).clear();
        if let Some(handle) = self.acceptor.take() {
            let _ = handle.join();
        }
    }
}

fn own_session_id() -> u32 {
    let leader = getsid(None).expect("getsid(0) succeeds");
    u32::try_from(leader.as_raw_nonzero().get()).expect("pid is positive")
}

fn accept_loop(
    listener: &UnixListener,
    state: &Arc<Mutex<State>>,
    stop: &Arc<AtomicBool>,
    held: &Arc<Mutex<Vec<UnixStream>>>,
    silent: bool,
    env: &Env,
) {
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) if silent => lock(held).push(stream),
            Ok((stream, _)) => {
                stream.set_nonblocking(false).expect("blocking stream");
                let state = Arc::clone(state);
                let env = env.clone();
                thread::spawn(move || serve_client(stream, &state, &env));
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(2));
            }
            Err(_) => break,
        }
    }
}

fn serve_client(stream: UnixStream, state: &Arc<Mutex<State>>, env: &Env) {
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    for line in BufReader::new(stream).lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = serde_json::from_str(&line).expect("valid JSON-RPC request");
        assert_eq!(request.get("jsonrpc"), Some(&json!("2.0")));
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let method = request
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
        let answer = dispatch(state, &method, &params, env);
        let reply = match answer {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(kind) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32000, "message": kind, "data": { "kind": kind } },
            }),
        };
        if writeln!(writer, "{reply}").is_err() {
            break;
        }
    }
}

fn dispatch(
    state: &Arc<Mutex<State>>,
    method: &str,
    params: &Value,
    env: &Env,
) -> Result<Value, &'static str> {
    let mut locked = lock(state);
    locked.calls.push((method.to_owned(), params.clone()));
    match method {
        "terminal.get" => {
            let target = str_field(params, "terminal");
            let found = locked
                .terminals
                .iter()
                .find(|it| it.address == target)
                .ok_or("not_found")?;
            Ok(found.to_json())
        }
        "terminal.list" => Ok(list_terminals(&locked, params)),
        "terminal.label" => apply_labels(&mut locked, params),
        "terminal.run" if locked.refuses_to_run => Err("refused"),
        "terminal.run" => Ok(handle_run(&mut locked, state, params, env)),
        _ => Err("method_not_found"),
    }
}

fn list_terminals(locked: &State, params: &Value) -> Value {
    let include_all = bool_field(params, "all");
    let filter = params.get("labels").and_then(Value::as_object);
    let terminals: Vec<Value> = locked
        .terminals
        .iter()
        .filter(|it| include_all || it.state != "finished")
        .filter(|it| matches_filter(&it.labels, filter))
        .map(TerminalRecord::to_json)
        .collect();
    json!({ "terminals": terminals, "hidden_finished": 0, "machines": [] })
}

fn matches_filter(labels: &BTreeMap<String, String>, filter: Option<&Map<String, Value>>) -> bool {
    let Some(required) = filter else {
        return true;
    };
    required
        .iter()
        .all(|(k, v)| labels.get(k).map(String::as_str) == v.as_str())
}

fn apply_labels(locked: &mut State, params: &Value) -> Result<Value, &'static str> {
    let target = str_field(params, "terminal").to_owned();
    let incoming = params
        .get("labels")
        .and_then(Value::as_object)
        .ok_or("invalid_params")?;
    let found = locked
        .terminals
        .iter_mut()
        .find(|it| it.address == target)
        .ok_or("not_found")?;
    let patch = patch_map(&mut found.labels, incoming)?;
    let reply = found.to_json();
    locked.label_patches.push((target, patch));
    Ok(reply)
}

fn patch_map(
    labels: &mut BTreeMap<String, String>,
    incoming: &Map<String, Value>,
) -> Result<BTreeMap<String, String>, &'static str> {
    let mut patch = BTreeMap::new();
    for (key, value) in incoming {
        let text = value.as_str().ok_or("invalid_params")?;
        patch.insert(key.clone(), text.to_owned());
        if text.is_empty() {
            labels.remove(key);
        } else {
            labels.insert(key.clone(), text.to_owned());
        }
    }
    Ok(patch)
}

fn handle_run(locked: &mut State, shared: &Arc<Mutex<State>>, params: &Value, env: &Env) -> Value {
    locked.next_id += 1;
    let address = format!("t{}", locked.next_id + 10);
    let parent = params
        .get("parent")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let rm = bool_field(params, "rm");
    let no_notify = bool_field(params, "no_notify");
    let cwd = PathBuf::from(params.get("cwd").and_then(Value::as_str).unwrap_or("/"));
    let argv: Vec<String> = params
        .get("argv")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    let labels: BTreeMap<String, String> = params
        .get("labels")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
        .collect();
    let record = TerminalRecord {
        address: address.clone(),
        pid: Some(own_session_id()),
        cwd: cwd.clone(),
        state: "live".to_owned(),
        app: None,
        labels: labels.clone(),
        parent: parent.clone(),
        rm,
        notify: !no_notify,
        argv: argv.clone(),
    };
    let reply = record.to_json();
    locked.terminals.push(record);
    locked.spawned.push(SpawnedFollower {
        address: address.clone(),
        parent,
        rm,
        no_notify,
        argv: argv.clone(),
        labels,
    });
    if let Some(child) = spawn_follower_process(&argv, &cwd, &address, params, env) {
        let shared = Arc::clone(shared);
        thread::spawn(move || reap_follower(child, &shared, &address, rm));
    }
    reply
}

fn spawn_follower_process(
    argv: &[String],
    cwd: &Path,
    address: &str,
    params: &Value,
    env: &Env,
) -> Option<Child> {
    let (program, rest) = argv.split_first()?;
    let mut command = Command::new(program);
    command
        .args(rest)
        .current_dir(cwd)
        .env_clear()
        .env("HOME", &env.user_home)
        .env("PATH", &env.bin_path)
        .env("HC_TERMINAL_ID", address)
        .env("HC_TERMINAL_SOCKET", &env.socket_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let overrides = params
        .get("env")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((k, v.as_str()?)));
    for (key, value) in overrides {
        command.env(key, value);
    }
    command.spawn().ok()
}

fn reap_follower(child: Child, shared: &Arc<Mutex<State>>, address: &str, rm: bool) {
    let Ok(output) = child.wait_with_output() else {
        return;
    };
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let mut locked = lock(shared);
    locked.follower_outputs.push(text);
    if rm {
        locked.terminals.retain(|it| it.address != address);
        return;
    }
    if let Some(found) = locked.terminals.iter_mut().find(|it| it.address == address) {
        "finished".clone_into(&mut found.state);
    }
}

fn str_field<'a>(params: &'a Value, key: &str) -> &'a str {
    params.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn bool_field(params: &Value, key: &str) -> bool {
    params.get(key).and_then(Value::as_bool).unwrap_or(false)
}

impl TerminalRecord {
    fn to_json(&self) -> Value {
        json!({
            "address": self.address,
            "argv": self.argv,
            "cols": 120,
            "created_ms": 1,
            "cwd": self.cwd,
            "labels": self.labels,
            "notify": self.notify,
            "parent": self.parent,
            "pid": self.pid,
            "rm": self.rm,
            "rows": 40,
            "screen": "exact",
            "state": self.state,
            "status": self.app.as_ref().map(|app| json!({
                "app": app,
                "state": "working",
            })),
        })
    }
}

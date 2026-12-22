//! Whether Codex will run a hook, asked of Codex itself.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::Obstacle;

/// How long Codex may take to answer. It took 0.03 seconds in a test.
const PATIENCE: Duration = Duration::from_secs(5);

/// How long it may take to stop once it has answered.
const GOODBYE: Duration = Duration::from_secs(1);

/// What keeps a hook with this command from running, according to Codex.
pub(crate) fn obstacle(codex: &Path, home: &Path, command: &str) -> Option<Obstacle> {
    let Some(hooks) = hooks(codex, home) else {
        return Some(Obstacle::Unknown);
    };
    let mut ours = hooks.iter().filter(|hook| hook["command"] == command);
    let first = ours.next().map_or(Some(Obstacle::Off), obstacle_of);
    first.or_else(|| ours.find_map(obstacle_of))
}

fn obstacle_of(hook: &Value) -> Option<Obstacle> {
    match hook["trustStatus"].as_str() {
        _ if hook["enabled"] != true => Some(Obstacle::Off),
        Some("trusted") => None,
        Some("untrusted" | "modified") => Some(Obstacle::Untrusted),
        _ => Some(Obstacle::Unknown),
    }
}

/// Every hook that Codex has loaded.
fn hooks(codex: &Path, home: &Path) -> Option<Vec<Value>> {
    let mut server = Server::start(codex, home)?;
    let client = json!({ "name": "ork", "title": "ork", "version": env!("CARGO_PKG_VERSION") });
    server.ask(1, "initialize", &json!({ "clientInfo": client }))?;
    server.send(&json!({ "method": "initialized" }))?;
    let answer = server.ask(2, "hooks/list", &json!({ "cwds": [home] }))?;
    let directories = answer.pointer("/result/data")?.as_array()?;
    let hooks = directories
        .iter()
        .filter_map(|entry| entry["hooks"].as_array());
    Some(hooks.flatten().cloned().collect())
}

/// The app server of Codex, which takes and gives one JSON object per line.
struct Server {
    process: Child,
    answers: mpsc::Receiver<Value>,
    deadline: Instant,
}

impl Server {
    fn start(codex: &Path, home: &Path) -> Option<Self> {
        let mut process = Command::new(codex)
            .args(["app-server", "--stdio"])
            .env("CODEX_HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let (sender, answers) = mpsc::channel();
        let output = BufReader::new(process.stdout.take()?);
        thread::spawn(move || {
            let lines = output.lines().map_while(Result::ok);
            let mut messages = lines.filter_map(|line| serde_json::from_str(&line).ok());
            messages.try_for_each(|message| sender.send(message))
        });
        Some(Self {
            process,
            answers,
            deadline: Instant::now() + PATIENCE,
        })
    }

    fn send(&mut self, message: &Value) -> Option<()> {
        writeln!(self.process.stdin.as_mut()?, "{message}").ok()
    }

    fn ask(&mut self, id: u64, method: &str, parameters: &Value) -> Option<Value> {
        self.send(&json!({ "id": id, "method": method, "params": parameters }))?;
        loop {
            let left = self.deadline.saturating_duration_since(Instant::now());
            let message = self.answers.recv_timeout(left).ok()?;
            if message.get("id").and_then(Value::as_u64) == Some(id) {
                return Some(message);
            }
        }
    }
}

impl Drop for Server {
    /// Lets it end by itself, which it does when its input ends, so that it can close its files.
    fn drop(&mut self) {
        drop(self.process.stdin.take());
        let deadline = Instant::now() + GOODBYE;
        while matches!(self.process.try_wait(), Ok(None)) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

//! The app server of Codex, which takes and gives one JSON object per line.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::process::{CallError, wait};

/// How long all the answers may take. They took 0.03 seconds in a test, but Codex may have to ask its
/// vendor for the models.
const PATIENCE: Duration = Duration::from_secs(10);

/// How long it may take to stop once it has answered.
const GOODBYE: Duration = Duration::from_secs(1);

pub(crate) struct AppServer {
    process: Child,
    answers: mpsc::Receiver<Value>,
    deadline: Instant,
    asked: u64,
}

impl AppServer {
    /// Starts it. The command is Codex, without arguments.
    pub(crate) fn start(codex: &mut Command) -> Result<Self, CallError> {
        let codex = codex
            .args(["app-server", "--stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut process = codex.spawn().map_err(CallError::Broken)?;
        let (sender, answers) = mpsc::channel();
        let output = process.stdout.take();
        thread::spawn(move || {
            let lines = output
                .into_iter()
                .flat_map(|output| BufReader::new(output).lines());
            let mut messages = lines
                .map_while(Result::ok)
                .filter_map(|line| serde_json::from_str(&line).ok());
            messages.try_for_each(|message| sender.send(message))
        });
        let mut server = Self {
            process,
            answers,
            deadline: Instant::now() + PATIENCE,
            asked: 0,
        };
        let client = json!({ "name": "ork", "title": "ork", "version": env!("CARGO_PKG_VERSION") });
        server.ask("initialize", &json!({ "clientInfo": client }))?;
        server.send(&json!({ "method": "initialized" }))?;
        Ok(server)
    }

    fn send(&mut self, message: &Value) -> Result<(), CallError> {
        let stdin = self.process.stdin.as_mut().ok_or(CallError::Slow)?;
        writeln!(stdin, "{message}").map_err(CallError::Broken)
    }

    /// Asks one question and waits for its result.
    pub(crate) fn ask(&mut self, method: &str, parameters: &Value) -> Result<Value, CallError> {
        self.asked += 1;
        let id = self.asked;
        self.send(&json!({ "id": id, "method": method, "params": parameters }))?;
        loop {
            let left = self.deadline.saturating_duration_since(Instant::now());
            let message = self.answers.recv_timeout(left);
            let mut message = message.map_err(|_| CallError::Slow)?;
            if message.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = message.pointer("/error/message").and_then(Value::as_str) {
                // Some have several lines.
                return Err(CallError::Refused(error.trim().replace('\n', " ")));
            }
            return Ok(message.get_mut("result").map_or_default(Value::take));
        }
    }
}

impl Drop for AppServer {
    /// Lets it end by itself, which it does when its input ends, so that it can close its files.
    fn drop(&mut self) {
        drop(self.process.stdin.take());
        let _ = wait(&mut self.process, GOODBYE);
    }
}

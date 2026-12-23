//! The app server of Codex, which takes and gives one JSON object per line.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::process::{CallError, Group, all, collect, complaint, wait};

/// How long all the answers may take. They took 0.03 seconds in a test, but Codex may have to ask its
/// vendor for the models.
const PATIENCE: Duration = Duration::from_secs(10);

/// How long it may take to stop once it has answered.
const GOODBYE: Duration = Duration::from_secs(1);

pub(crate) struct AppServer {
    process: Child,
    answers: mpsc::Receiver<Value>,
    complaints: mpsc::Receiver<Vec<u8>>,
    deadline: Instant,
    asked: u64,
    rpc: bool,
    group: Option<Group>,
}

impl AppServer {
    /// Starts it. The command is Codex, without arguments.
    pub(crate) fn start(codex: &mut Command) -> Result<Self, CallError> {
        Self::start_with(codex, PATIENCE)
    }

    pub(crate) fn start_with(codex: &mut Command, patience: Duration) -> Result<Self, CallError> {
        codex.args(["app-server", "--stdio"]);
        let mut server = Self::connect(codex, patience, false)?;
        let client = json!({ "name": "ork", "title": "ork", "version": env!("CARGO_PKG_VERSION") });
        server.ask("initialize", &json!({ "clientInfo": client }))?;
        server.send(&json!({ "method": "initialized" }))?;
        Ok(server)
    }

    /// The shared line protocol; Kiro supplies its own initialization and arguments.
    pub(crate) fn connect(
        command: &mut Command,
        patience: Duration,
        rpc: bool,
    ) -> Result<Self, CallError> {
        command
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut process = command.spawn().map_err(CallError::Broken)?;
        let group = Some(Group::of(&process));
        let complaints = collect(process.stderr.take());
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
        Ok(Self {
            process,
            answers,
            complaints,
            deadline: Instant::now() + patience,
            asked: 0,
            rpc,
            group,
        })
    }

    fn send(&mut self, message: &Value) -> Result<(), CallError> {
        let stdin = self.process.stdin.as_mut().ok_or(CallError::Slow)?;
        writeln!(stdin, "{message}").map_err(CallError::Broken)
    }

    /// Asks one question and waits for its result.
    pub(crate) fn ask(&mut self, method: &str, parameters: &Value) -> Result<Value, CallError> {
        self.asked += 1;
        let id = self.asked;
        let mut message = json!({ "id": id, "method": method, "params": parameters });
        if self.rpc
            && let Some(object) = message.as_object_mut()
        {
            object.insert("jsonrpc".to_owned(), json!("2.0"));
        }
        self.send(&message)?;
        loop {
            if Instant::now() >= self.deadline {
                return Err(CallError::Slow);
            }
            let left = self.deadline.saturating_duration_since(Instant::now());
            let mut message = match self.answers.recv_timeout(left) {
                Ok(message) => message,
                Err(mpsc::RecvTimeoutError::Timeout) => return Err(CallError::Slow),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(CallError::Refused(complaint(b"", &all(&self.complaints))));
                }
            };
            if message.get("method").is_some()
                || message.get("id").and_then(Value::as_u64) != Some(id)
            {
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
        if Instant::now() >= self.deadline {
            drop(self.group.take());
        }
        let _ = wait(&mut self.process, GOODBYE);
        drop(self.group.take());
    }
}

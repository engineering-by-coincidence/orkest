//! ork mcp: presence and mail as tools, for agents whose commands run in a sandbox.
//!
//! The harness writes one JSON-RPC message per line, and reads the answers the same way. Its client may
//! try a newer protocol first, and takes an error as the sign to use the one that all of them know.

mod tools;

use std::collections::HashSet;
use std::io::{self, BufRead};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use ork_harness::Harness;
use ork_mail::Taken;
use ork_sessions::{Session, Sessions};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::commands::mail::Desk;
use crate::commands::{focus, home, status};
use crate::environment::{self, Environment};
use crate::error::Error;
use crate::output;
use crate::texts::{self, Access};
use tools::{Call, LONGEST_WAIT, Tool};

/// What went wrong with a message, for the client.
type Failure = (i32, &'static str);
const NO_MESSAGE: Failure = (-32700, "this is no message");
const NO_METHOD: Failure = (-32601, "there is no such method");

#[derive(Deserialize)]
struct Message {
    /// Only a request has one. Everything else needs no answer.
    id: Option<Value>,
    #[serde(default)]
    method: String,
    #[serde(default)]
    params: Value,
}

struct Server<'a> {
    harness: Harness,
    environment: &'a Environment,
    /// False when the harness has gone. Then nobody waits for an answer.
    is_open: AtomicBool,
    /// The requests that nobody waits for any more, although the harness is there.
    cancelled: Mutex<HashSet<Value>>,
}

pub(crate) fn run(harness: Harness, environment: &Environment) -> Result<(), Error> {
    let server = Server {
        harness,
        environment,
        is_open: AtomicBool::new(true),
        cancelled: Mutex::default(),
    };
    let server = &server;
    thread::scope(|scope| {
        let result = io::stdin().lock().split(b'\n').try_for_each(|line| {
            let line = line.map_err(Error::Input)?;
            let Ok(message) = serde_json::from_slice::<Message>(&line) else {
                return answer(&Value::Null, Err(NO_MESSAGE));
            };
            let Some(id) = message.id else {
                server.note(&message.method, &message.params);
                return Ok(());
            };
            if message.method != "tools/call" {
                return answer(&id, server.introduce(&message.method, &message.params));
            }
            // It answers others while this one waits for mail.
            scope.spawn(move || server.call(&id, message.params));
            Ok(())
        });
        server.is_open.store(false, Ordering::Relaxed);
        result
    })
}

fn answer(id: &Value, result: Result<Value, Failure>) -> Result<(), Error> {
    output::line(&match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
        }
    })
}

impl Server<'_> {
    /// Answers what a client asks before it calls a tool. A worker is no session, so there is nothing
    /// in here for it.
    fn introduce(&self, method: &str, params: &Value) -> Result<Value, Failure> {
        let access = Access::of(self.harness, &self.environment.program);
        let is_worker = self.environment.is_worker;
        match method {
            "initialize" => Ok(json!({
                // All that this server uses is the same in every version.
                "protocolVersion": params.get("protocolVersion"),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "ork", "version": env!("CARGO_PKG_VERSION") },
                "instructions": (!is_worker).then(|| texts::instructions(access)),
            })),
            "ping" => Ok(json!({})),
            "tools/list" if is_worker => Ok(json!({ "tools": [] })),
            "tools/list" => Ok(json!({ "tools": tools::list(self.harness) })),
            _ => Err(NO_METHOD),
        }
    }

    /// Notes what a client says that needs no answer.
    fn note(&self, method: &str, params: &Value) {
        if method == "notifications/cancelled" {
            let request = params.get("requestId").cloned();
            self.cancelled().extend(request);
        }
    }

    fn cancelled(&self) -> MutexGuard<'_, HashSet<Value>> {
        let cancelled = self.cancelled.lock();
        cancelled.unwrap_or_else(PoisonError::into_inner)
    }

    /// Calls a tool, and answers if somebody still waits for that. If it fails, its agent reads why.
    fn call(&self, id: &Value, params: Value) -> Result<(), Error> {
        let result = self.execute(id, params);
        // The client can give the same id to another request later.
        if self.cancelled().remove(id) {
            return Ok(());
        }
        let (text, taken, is_error) = match result {
            Ok((text, taken)) => (text, taken, false),
            Err(error) => (format!("error: {error}"), None, true),
        };
        let content = json!([{ "type": "text", "text": text }]);
        answer(id, Ok(json!({ "content": content, "isError": is_error })))?;
        if !self.cancelled().remove(id) {
            let _ = taken.map(Taken::commit);
        }
        Ok(())
    }

    fn execute(&self, id: &Value, params: Value) -> Result<(String, Option<Taken>), Error> {
        let call: Call = serde_json::from_value(params).map_err(Error::Tool)?;
        let tool = call.tool().map_err(Error::Tool)?;
        let home = home(self.environment)?;
        let sessions = Sessions::new(home.root());
        let own = self.caller(&call.added, &sessions)?;
        let access = Access::Tool(&self.environment.program);
        let desk = |own| Desk::new(&home, own, access, self.environment);
        let text = match (tool, own) {
            (Tool::Status {}, own) => status::look(&home, own, self.environment)?.to_string(),
            (_, None) => {
                let program = self.environment.program.clone();
                return Err(Error::UnknownSession(program));
            }
            (Tool::Focus { text }, Some(own)) => {
                focus::set(&home, &sessions, own, &text, self.environment)?.to_string()
            }
            (Tool::MailSend { to, text, quiet }, Some(own)) => {
                if to.contains('@') {
                    // Harnesses hear that these tools stay on this machine.
                    let how = texts::send_elsewhere(&to, &self.environment.program);
                    return Err(Error::Remote(format!(
                        "this tool does not reach that: {how}"
                    )));
                }
                desk(own).send(&to, &text, quiet)?.to_string()
            }
            (Tool::MailRead { wait }, Some(own)) => {
                let longest = Duration::from_secs(wait.min(LONGEST_WAIT));
                let report = desk(own).wait(
                    || !self.cancelled().contains(id),
                    |waited| waited < longest && self.is_open.load(Ordering::Relaxed),
                )?;
                let text = report.to_string();
                return Ok((text, report.into_taken()));
            }
            (Tool::MailAck { ids }, Some(own)) => desk(own).acknowledge(&ids)?.to_string(),
        };
        Ok((text, None))
    }

    /// The session that calls, if its hooks have reported it.
    fn caller(&self, added: &Value, sessions: &Sessions) -> Result<Option<Session>, Error> {
        let now = environment::now().as_secs();
        let harness = self.harness.name();
        if self.harness == Harness::ClaudeCode {
            let own = sessions.in_process(harness, self.environment.parent, now);
            return own.map_err(Error::Look);
        }
        let id = self.harness.caller(added);
        Ok(id.and_then(|id| sessions.innermost(&[(harness, id)], now)))
    }
}

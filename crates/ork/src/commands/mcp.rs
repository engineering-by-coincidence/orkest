//! ork mcp: presence and mail as tools, for agents whose commands run in a sandbox.
//!
//! The harness writes one JSON-RPC message per line, and reads the answers the same way. Its client may
//! try a newer protocol first, and takes an error as the sign to use the one that all of them know.

mod tools;

use std::io::{self, BufRead};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use ork_harness::Harness;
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
}

pub(crate) fn run(harness: Harness, environment: &Environment) -> Result<(), Error> {
    let server = Server {
        harness,
        environment,
        is_open: AtomicBool::new(true),
    };
    let server = &server;
    thread::scope(|scope| {
        let result = io::stdin().lock().lines().try_for_each(|line| {
            let line = line.map_err(Error::Input)?;
            let Ok(message) = serde_json::from_str::<Message>(&line) else {
                return answer(&Value::Null, Err(NO_MESSAGE));
            };
            let Some(id) = message.id else {
                return Ok(());
            };
            if message.method != "tools/call" {
                return answer(&id, server.introduce(&message.method, &message.params));
            }
            // It answers others while this one waits for mail.
            scope.spawn(move || answer(&id, Ok(server.call(message.params))));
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

    /// Calls a tool. If that fails, its agent reads why.
    fn call(&self, params: Value) -> Value {
        let result = self.execute(params);
        let is_error = result.is_err();
        let text = result.unwrap_or_else(|error| format!("error: {error}"));
        json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
    }

    fn execute(&self, params: Value) -> Result<String, Error> {
        let call: Call = serde_json::from_value(params).map_err(Error::Tool)?;
        let tool = call.tool().map_err(Error::Tool)?;
        let home = home(self.environment)?;
        let sessions = Sessions::new(home.root());
        let own = self.caller(&call.added, &sessions)?;
        let desk = |own| Desk::new(&home, own, Access::Tool, self.environment);
        Ok(match (tool, own) {
            (Tool::Status {}, own) => status::look(&home, own)?.to_string(),
            (_, None) => {
                let program = self.environment.program.clone();
                return Err(Error::UnknownSession(program));
            }
            (Tool::Focus { text }, Some(own)) => focus::set(&sessions, own, &text)?.to_string(),
            (Tool::MailSend { to, text, quiet }, Some(own)) => {
                desk(own).send(&to, &text, quiet)?.to_string()
            }
            (Tool::MailRead { wait }, Some(own)) => {
                let longest = Duration::from_secs(wait.min(LONGEST_WAIT));
                let goes_on = |waited| waited < longest && self.is_open.load(Ordering::Relaxed);
                desk(own).wait(goes_on)?.to_string()
            }
            (Tool::MailAck { ids }, Some(own)) => desk(own).acknowledge(&ids)?.to_string(),
        })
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

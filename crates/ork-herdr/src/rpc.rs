//! JSON-RPC 2.0 client for the Herdr core Unix socket.

use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ork_home::{connect_until, remaining};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// Total time budget for one interaction with the core, so a slow or stuck socket never holds up a
/// hook or a command.
const PATIENCE: Duration = Duration::from_millis(300);

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub(crate) struct Terminal {
    pub address: String,
    #[serde(default)]
    pub cwd: PathBuf,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    #[serde(default)]
    pub status: Option<Status>,
    /// The terminal that it was started from.
    #[serde(default)]
    pub parent: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub(crate) struct Status {
    #[serde(default)]
    pub app: Option<String>,
    #[serde(default)]
    pub state: String,
}

#[derive(Deserialize)]
struct ListResult {
    terminals: Vec<Terminal>,
}

pub(crate) struct Child<'a> {
    pub argv: &'a [String],
    pub cwd: &'a Path,
    pub env: BTreeMap<String, String>,
    pub labels: BTreeMap<String, String>,
    /// Whether it goes on when the program of its parent has ended.
    pub outlive_parent: bool,
}

pub(crate) trait Exchange {
    fn ask(&mut self, method: &str, params: Value) -> io::Result<Value>;
}

pub(crate) struct Core<Transport> {
    transport: Transport,
}

impl Core<Socket> {
    pub(crate) fn connect(socket: &Path, deadline: Option<Instant>) -> Self {
        let cap = Instant::now() + PATIENCE;
        Self::until(socket, deadline.map_or(cap, |it| it.min(cap)))
    }

    /// For someone who needs the answer, and can wait for it.
    pub(crate) fn until(socket: &Path, deadline: Instant) -> Self {
        Self {
            transport: Socket {
                path: socket.to_path_buf(),
                stream: None,
                deadline,
                next_id: 0,
            },
        }
    }
}

impl<Transport: Exchange> Core<Transport> {
    #[cfg(test)]
    pub(crate) fn with_transport(transport: Transport) -> Self {
        Self { transport }
    }

    pub(crate) fn get(&mut self, terminal: &str) -> io::Result<Terminal> {
        self.call("terminal.get", json!({ "terminal": terminal }))
    }

    pub(crate) fn list(&mut self) -> io::Result<Vec<Terminal>> {
        let listed: ListResult = self.call("terminal.list", json!({}))?;
        Ok(listed.terminals)
    }

    pub(crate) fn label(
        &mut self,
        terminal: &str,
        labels: &BTreeMap<String, String>,
    ) -> io::Result<()> {
        if labels.is_empty() {
            return Ok(());
        }
        let _: Value = self.call(
            "terminal.label",
            json!({ "terminal": terminal, "labels": labels }),
        )?;
        Ok(())
    }

    pub(crate) fn run(&mut self, parent: &str, child: &Child<'_>) -> io::Result<Terminal> {
        self.call(
            "terminal.run",
            json!({
                "parent": parent,
                "rm": true,
                "no_notify": true,
                "outlive_parent": child.outlive_parent,
                "cwd": child.cwd,
                "env": child.env,
                "argv": child.argv,
                "labels": child.labels,
            }),
        )
    }

    fn call<Answer: DeserializeOwned>(
        &mut self,
        method: &str,
        params: Value,
    ) -> io::Result<Answer> {
        let value = self.transport.ask(method, params)?;
        serde_json::from_value(value).map_err(io::Error::other)
    }
}

pub(crate) struct Socket {
    path: PathBuf,
    stream: Option<BufReader<UnixStream>>,
    deadline: Instant,
    next_id: u64,
}

impl Exchange for Socket {
    fn ask(&mut self, method: &str, params: Value) -> io::Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        let request = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let line = format!("{request}\n");
        let had_stream = self.stream.is_some();
        match self.send_and_read(id, line.as_bytes()) {
            Err(error) if had_stream && error.kind() == io::ErrorKind::UnexpectedEof => {
                self.stream = None;
                self.send_and_read(id, line.as_bytes())
            }
            other => other,
        }
    }
}

impl Socket {
    fn send_and_read(&mut self, id: u64, request: &[u8]) -> io::Result<Value> {
        if self.stream.is_none() {
            self.stream = Some(BufReader::new(connect_until(&self.path, self.deadline)?));
        }
        let left = remaining(self.deadline)?;
        let Some(reader) = self.stream.as_mut() else {
            return Err(io::ErrorKind::NotConnected.into());
        };
        reader.get_ref().set_write_timeout(Some(left))?;
        if let Err(error) = reader.get_mut().write_all(request) {
            self.stream = None;
            return Err(error);
        }
        loop {
            let line = read_line_until(reader, self.deadline)?;
            if line.is_empty() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let Ok(mut message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if message.get("method").is_some()
                || message.get("id").and_then(Value::as_u64) != Some(id)
            {
                continue;
            }
            if message.get("error").is_some() {
                return Err(io::Error::other("core refused the request"));
            }
            return Ok(message.get_mut("result").map_or(Value::Null, Value::take));
        }
    }
}

fn read_line_until(reader: &mut BufReader<UnixStream>, deadline: Instant) -> io::Result<String> {
    let mut line = Vec::new();
    loop {
        let left = remaining(deadline)?;
        reader.get_ref().set_read_timeout(Some(left))?;
        let available = match reader.fill_buf() {
            Ok([]) => return Ok(String::from_utf8_lossy(&line).into_owned()),
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if let Some(end) = available.iter().position(|byte| *byte == b'\n') {
            let used = end + 1;
            line.extend_from_slice(available.get(..used).unwrap_or_default());
            reader.consume(used);
            return Ok(String::from_utf8_lossy(&line).into_owned());
        }
        let count = available.len();
        line.extend_from_slice(available);
        reader.consume(count);
    }
}

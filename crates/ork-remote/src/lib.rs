//! Calling `ork` on another machine through the user's own `ssh`.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::thread;

/// What `ssh` ends with when there is no connection, or when it breaks off.
pub const NO_CONNECTION: u8 = 255;

/// What a shell ends with when it does not find the program.
pub const NOT_FOUND: u8 = 127;

const SSH_OPTIONS: &[&str] = &[
    "-T", "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes", "-o", "ForwardAgent=no", "-o",
    "ForwardX11=no", "-o", "ClearAllForwardings=yes", "-o", "RemoteCommand=none", "-o",
    "ConnectTimeout=10", "-o", "ServerAliveInterval=15", "-o", "ServerAliveCountMax=4", "--",
];

/// One invocation of `ork` on another machine.
pub struct Call<'a> {
    pub ssh: &'a Path,
    pub host: &'a str,
    pub arguments: &'a [String],
    pub input: Option<&'a str>,
    pub without: &'a [OsString],
}

/// What a remote invocation wrote and ended with.
pub struct Output {
    pub code: u8,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Call<'_> {
    /// Passes standard output and standard error straight on and returns the exit code.
    pub fn forward(&self) -> io::Result<u8> {
        let mut child = self.spawn(Stdio::inherit(), Stdio::inherit())?;
        let (stdin, input) = (child.stdin.take(), self.input);
        thread::scope(|scope| {
            let writer = scope.spawn(move || write_input(stdin, input));
            let status = child.wait()?;
            writer.join().unwrap_or(Ok(()))?;
            Ok(exit_code(status))
        })
    }

    /// Collects standard output and standard error and returns them with the exit code.
    pub fn collect(&self) -> io::Result<Output> {
        let mut child = self.spawn(Stdio::piped(), Stdio::piped())?;
        let (stdin, input) = (child.stdin.take(), self.input);
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        thread::scope(|scope| {
            let writer = scope.spawn(move || write_input(stdin, input));
            let out = scope.spawn(move || read_all(stdout));
            let err = scope.spawn(move || read_all(stderr));
            let status = child.wait()?;
            writer.join().unwrap_or(Ok(()))?;
            Ok(Output {
                code: exit_code(status),
                stdout: out.join().unwrap_or_else(|_| Ok(Vec::new()))?,
                stderr: err.join().unwrap_or_else(|_| Ok(Vec::new()))?,
            })
        })
    }

    fn spawn(&self, stdout: Stdio, stderr: Stdio) -> io::Result<Child> {
        if self.host.contains('\0') || self.arguments.iter().any(|arg| arg.contains('\0')) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "NUL in argument",
            ));
        }
        let mut command = Command::new(self.ssh);
        for variable in self.without {
            command.env_remove(variable);
        }
        command
            .args(SSH_OPTIONS)
            .arg(self.host)
            .arg(remote_command(self.arguments));
        let stdin = if self.input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        };
        command.stdin(stdin).stdout(stdout).stderr(stderr).spawn()
    }
}

fn remote_command(arguments: &[String]) -> String {
    let mut inner = String::from("exec env \"PATH=$HOME/.local/bin:$PATH\" ork");
    for argument in arguments {
        inner.push(' ');
        inner.push_str(&quote(argument));
    }
    format!("exec \"$SHELL\" -lc {}", quote(&inner))
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

fn write_input(stdin: Option<ChildStdin>, input: Option<&str>) -> io::Result<()> {
    let Some(mut stdin) = stdin else {
        return Ok(());
    };
    match stdin.write_all(input.unwrap_or_default().as_bytes()) {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => Err(error),
        _ => Ok(()),
    }
}

fn read_all(stream: Option<impl Read>) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if let Some(mut stream) = stream {
        stream.read_to_end(&mut bytes)?;
    }
    Ok(bytes)
}

fn exit_code(status: ExitStatus) -> u8 {
    status
        .code()
        .or_else(|| status.signal().map(|signal| 128 + signal))
        .and_then(|code| u8::try_from(code).ok())
        .unwrap_or(1)
}

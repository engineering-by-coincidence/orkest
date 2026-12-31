//! The sandbox every behaviour test runs in.

use std::ffi::OsStr;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// A hung command fails the test instead of hanging the suite.
const TIME_LIMIT: Duration = Duration::from_secs(30);

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A private directory tree, removed when the test ends.
pub(crate) struct Sandbox {
    root: PathBuf,
}

/// What one run of a program produced.
pub(crate) struct Run {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

impl Sandbox {
    pub(crate) fn new() -> Self {
        let name = format!(
            "ork-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().join(name);
        for directory in ["bin", "user"] {
            fs::create_dir_all(root.join(directory)).expect("the sandbox directory can be created");
        }
        Self { root }
    }

    /// The user's home inside the sandbox.
    pub(crate) fn user_home(&self) -> PathBuf {
        self.root.join("user")
    }

    /// Where ork keeps its files when no variable names another place.
    pub(crate) fn ork_home(&self) -> PathBuf {
        self.user_home().join(".cache/ork")
    }

    /// A path inside the sandbox that nothing has created.
    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// A repository with a second worktree elsewhere, as git lays them out.
    pub(crate) fn repository(&self) -> (PathBuf, PathBuf) {
        let (main, second) = (self.path("website"), self.path("fix"));
        let own = main.join(".git/worktrees/fix");
        for directory in [&own, &main.join("src"), &second] {
            fs::create_dir_all(directory).expect("the directory can be created");
        }
        let link = format!("gitdir: {}\n", own.display());
        fs::write(second.join(".git"), link).expect("the link can be written");
        fs::write(own.join("commondir"), "../..\n").expect("the file can be written");
        let back = format!("{}\n", second.join(".git").display());
        fs::write(own.join("gitdir"), back).expect("the backlink can be written");
        let real = |path: &Path| fs::canonicalize(path).expect("the directory exists");
        (real(&main), real(&second))
    }

    /// Writes a shell script that can be started. One under bin is on the PATH, which has nothing else.
    pub(crate) fn script(&self, name: &str, text: &str) -> PathBuf {
        let path = self.path(name);
        fs::write(&path, format!("#!/bin/sh\n{text}\n")).expect("the script can be written");
        fs::set_permissions(&path, PermissionsExt::from_mode(0o755)).expect("it can be started");
        path
    }

    /// Runs the binary with only the sandbox's own environment.
    pub(crate) fn ork(&self, arguments: &[&str]) -> Run {
        self.prepare(arguments).run()
    }

    /// Runs the binary with extra environment variables.
    pub(crate) fn ork_with(&self, arguments: &[&str], variables: &[(&str, &OsStr)]) -> Run {
        variables
            .iter()
            .fold(self.prepare(arguments), |invocation, (name, value)| {
                invocation.env(name, value)
            })
            .run()
    }

    /// The binary, for a test that sets up more than its arguments.
    pub(crate) fn prepare(&self, arguments: &[&str]) -> Invocation {
        self.program(env!("CARGO_BIN_EXE_ork"), arguments)
    }

    /// Another program, named by its full path, in the same environment as the binary.
    pub(crate) fn program(&self, path: &str, arguments: &[&str]) -> Invocation {
        let mut command = Command::new(path);
        command
            .args(arguments)
            .current_dir(&self.root)
            .env_clear()
            .env("HOME", self.user_home())
            .env("PATH", self.root.join("bin"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Invocation {
            command,
            input: Vec::new(),
        }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// A program that is ready to run.
pub(crate) struct Invocation {
    command: Command,
    input: Vec<u8>,
}

impl Invocation {
    pub(crate) fn in_dir(mut self, directory: &Path) -> Self {
        self.command.current_dir(directory);
        self
    }

    pub(crate) fn env(mut self, name: &str, value: impl AsRef<OsStr>) -> Self {
        self.command.env(name, value);
        self
    }

    pub(crate) fn without(mut self, name: &str) -> Self {
        self.command.env_remove(name);
        self
    }

    /// Puts the program in a process group of its own, so that a signal to the group reaches no test.
    pub(crate) fn in_own_group(mut self) -> Self {
        self.command.process_group(0);
        self
    }

    /// What the program reads on its standard input, which then ends.
    pub(crate) fn input(mut self, text: &str) -> Self {
        text.as_bytes().clone_into(&mut self.input);
        self
    }

    /// Gives the program these in place of its standard input and output.
    pub(crate) fn between(mut self, input: impl Into<Stdio>, output: impl Into<Stdio>) -> Self {
        self.command.stdin(input).stdout(output);
        self
    }

    pub(crate) fn run(self) -> Run {
        self.start().finish()
    }

    /// Starts the program with a standard input that stays open.
    pub(crate) fn converse(mut self) -> Conversation {
        let mut child = Reaped(self.command.spawn().expect("the program starts"));
        let stdin = child.0.stdin.take().expect("its input is a pipe");
        let stdout = child.0.stdout.take().expect("its output is a pipe");
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                // The test may have ended.
                let _ = sender.send(line);
            }
        });
        Conversation {
            _child: child,
            stdin,
            lines,
        }
    }

    /// Starts the program and returns at once, so that a test can have several running.
    pub(crate) fn start(mut self) -> Running {
        let mut child = Reaped(self.command.spawn().expect("the program starts"));
        if let Some(mut stdin) = child.0.stdin.take() {
            // A program that exits without reading its input has not failed.
            thread::spawn(move || stdin.write_all(&self.input));
        }
        Running {
            stdout: reader(child.0.stdout.take()),
            stderr: reader(child.0.stderr.take()),
            child,
        }
    }
}

/// A program that answers what it reads, line by line. Dropping it stops it.
pub(crate) struct Conversation {
    _child: Reaped,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
}

impl Conversation {
    pub(crate) fn say(&mut self, line: impl AsRef<[u8]>) {
        let line = [line.as_ref(), b"\n"].concat();
        let said = self.stdin.write_all(&line);
        said.expect("the program reads its input");
    }

    /// The next line that the program writes.
    pub(crate) fn hear(&self) -> String {
        let line = self.lines.recv_timeout(TIME_LIMIT);
        line.expect("the program answers in time")
    }
}

/// A program that was started. Dropping it stops it.
pub(crate) struct Running {
    child: Reaped,
    stdout: thread::JoinHandle<String>,
    stderr: thread::JoinHandle<String>,
}

impl Running {
    pub(crate) fn id(&self) -> u32 {
        self.child.0.id()
    }

    pub(crate) fn finish(mut self) -> Run {
        let deadline = Instant::now() + TIME_LIMIT;
        let status = loop {
            let status = self.child.0.try_wait();
            if let Some(status) = status.expect("the program can be waited for") {
                break status;
            }
            assert!(
                Instant::now() < deadline,
                "the program was still running after {TIME_LIMIT:?}"
            );
            thread::sleep(Duration::from_millis(2));
        };
        Run {
            code: status.code(),
            stdout: self.stdout.join().expect("standard output is readable"),
            stderr: self.stderr.join().expect("standard error is readable"),
        }
    }
}

/// A child process that never outlives its test.
struct Reaped(Child);

impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn reader<Stream: Read + Send + 'static>(stream: Option<Stream>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut stream) = stream {
            stream
                .read_to_string(&mut text)
                .expect("the output is UTF-8");
        }
        text
    })
}

/// Waits for something that another program does.
pub(crate) fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIME_LIMIT;
    while !ready() {
        assert!(Instant::now() < deadline, "waited too long for {what}");
        thread::sleep(Duration::from_millis(2));
    }
}

/// Compares text with a file under tests/cli/snapshots. Run "cargo xtask bless" to accept a change.
#[expect(
    clippy::disallowed_methods,
    reason = "blessing is switched on from outside the test"
)]
pub(crate) fn assert_snapshot(name: &str, actual: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/cli/snapshots")
        .join(name);
    if std::env::var_os("ORK_BLESS").is_some() {
        fs::create_dir_all(path.parent().expect("a snapshot has a directory"))
            .expect("the snapshot directory can be created");
        fs::write(&path, actual).expect("the snapshot can be written");
        return;
    }
    let expected = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{name}: {error}; to create it, run: cargo xtask bless"));
    assert_eq!(
        actual, expected,
        "{name} changed; read the diff, then run: cargo xtask bless"
    );
}

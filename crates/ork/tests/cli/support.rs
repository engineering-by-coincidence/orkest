//! The sandbox every behaviour test runs in.

use std::ffi::OsStr;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// A hung command fails the test instead of hanging the suite.
const TIME_LIMIT: Duration = Duration::from_secs(10);

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A private directory tree, removed when the test ends.
pub(crate) struct Sandbox {
    root: PathBuf,
}

/// What one run of the binary produced.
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

    /// A path inside the sandbox that nothing has created.
    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// Runs the binary with only the sandbox's own environment.
    pub(crate) fn ork(&self, arguments: &[&str]) -> Run {
        self.ork_with(arguments, &[])
    }

    /// Runs the binary with extra environment variables.
    pub(crate) fn ork_with(&self, arguments: &[&str], variables: &[(&str, &OsStr)]) -> Run {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ork"));
        command
            .args(arguments)
            .current_dir(&self.root)
            .env_clear()
            .env("HOME", self.user_home())
            .env("PATH", self.root.join("bin"))
            .envs(variables.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        finish(command)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn finish(mut command: Command) -> Run {
    let mut child = command.spawn().expect("the binary starts");
    let stdout = reader(child.stdout.take());
    let stderr = reader(child.stderr.take());
    let deadline = Instant::now() + TIME_LIMIT;
    let status = loop {
        if let Some(status) = child.try_wait().expect("the binary can be waited for") {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("the binary was still running after {TIME_LIMIT:?}");
        }
        thread::sleep(Duration::from_millis(2));
    };
    Run {
        code: status.code(),
        stdout: stdout.join().expect("standard output is readable"),
        stderr: stderr.join().expect("standard error is readable"),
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
    let expected = fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(
        actual, expected,
        "{name} changed; read the diff, then run: cargo xtask bless"
    );
}

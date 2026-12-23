//! Waiting for a program that may hang.

use std::process::{Child, ExitStatus};
use std::time::{Duration, Instant};
use std::{io, thread};

/// Waits for a program to end. One that takes longer than this is ended, and has no status.
pub(crate) fn wait(process: &mut Child, patience: Duration) -> io::Result<Option<ExitStatus>> {
    let deadline = Instant::now() + patience;
    loop {
        if let Some(status) = process.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            process.kill()?;
            process.wait()?;
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(5));
    }
}

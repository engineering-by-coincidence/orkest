//! The full output of recent runs, so nobody runs a suite again to see what scrolled away.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// How many runs keep their output.
const KEPT: usize = 40;

pub struct Log {
    pub path: PathBuf,
    pub(crate) file: File,
}

impl Log {
    pub(crate) fn create(directory: &Path) -> io::Result<Self> {
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        // Names sort by age. Only the holder of the gate creates one, so they do not collide.
        let path = directory.join(format!("{seconds:012}-{}.log", std::process::id()));
        // This comes first. The new one sorts before the others when the clock was set back.
        prune(directory);
        let file = File::create(&path)?;
        Ok(Self { path, file })
    }
}

/// Makes room for one more. A log that cannot be removed now is tried again on the next run.
fn prune(directory: &Path) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort_unstable();
    let excess = (paths.len() + 1).saturating_sub(KEPT);
    for path in paths.iter().take(excess) {
        let _ = fs::remove_file(path);
    }
}

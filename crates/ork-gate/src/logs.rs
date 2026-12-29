//! The full output of recent runs, so nobody runs a suite again to see what scrolled away.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// How many runs keep their output.
const KEPT: usize = 40;
const BYTES: u64 = 256 * 1024 * 1024;

pub struct Log {
    pub path: PathBuf,
    pub(crate) file: File,
}

impl Log {
    pub(crate) fn create(directory: &Path) -> io::Result<Self> {
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        // Names sort by age. Two simultaneous turns have different process ids.
        let path = directory.join(format!("{seconds:012}-{}.log", std::process::id()));
        // This comes first. The new one sorts before the others when the clock was set back.
        prune(directory);
        let file = File::create(&path)?;
        file.try_lock()?;
        Ok(Self { path, file })
    }
}

/// Makes room for one more. A log that cannot be removed now is tried again on the next run.
fn prune(directory: &Path) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let mut paths: Vec<_> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| is_log(path))
        .collect();
    paths.sort_unstable();
    let mut count = paths.len() + 1;
    // A live log occupies a slot but its final size is unknown until the next rotation.
    let mut finished: Vec<_> = paths
        .into_iter()
        .filter_map(|path| {
            let file = File::open(&path).ok()?;
            file.try_lock_shared().ok()?;
            Some((path, file.metadata().ok()?.len()))
        })
        .collect();
    // A single oversized output cannot fit. Remove it before sacrificing smaller runs.
    finished.sort_by_key(|(_, size)| *size <= BYTES);
    let mut bytes = finished
        .iter()
        .map(|(_, size)| u128::from(*size))
        .sum::<u128>();
    for (path, size) in finished {
        if count <= KEPT && bytes <= u128::from(BYTES) {
            break;
        }
        if fs::remove_file(path).is_ok() {
            count -= 1;
            bytes -= u128::from(size);
        }
    }
}

fn is_log(path: &Path) -> bool {
    let Some((stamp, pid)) = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(".log"))
        .and_then(|name| name.split_once('-'))
    else {
        return false;
    };
    stamp.len() == 12
        && stamp.bytes().all(|b| b.is_ascii_digit())
        && pid.parse::<u32>().is_ok_and(|n| pid == n.to_string())
}

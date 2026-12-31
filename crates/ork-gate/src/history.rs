//! Live waiters in publication order and a bounded local record of completed commands.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ork_home::{create_private, replace};
use serde::{Deserialize, Serialize};

use crate::trends::{Completion, Event};
use crate::{Exclusion, Gate, Holder, Policy, Sample, read, sign, taken};

#[derive(Deserialize, Serialize, Debug)]
pub struct Waiting {
    pub holder: Holder,
    pub since: u64,
    order: u64,
    pub(crate) policy: Option<Policy>,
    pub reason: String,
    /// First admission sample when the current pressure wait began.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure_at_start: Option<Sample>,
}

/// An interrupted wait releases its file lock even if it leaves the file behind.
pub(crate) struct Ticket {
    path: PathBuf,
    file: File,
    waiting: Waiting,
}

impl Ticket {
    pub(crate) fn new(
        gate: &Gate,
        holder: &Holder,
        policy: Policy,
        reason: &str,
        pressure_at_start: Option<Sample>,
    ) -> io::Result<Self> {
        let directory = gate.directory.join("waiting");
        create_private(&directory)?;
        // Serialize publication and pruning so another writer never sees a new file unlocked.
        let writer = gate.open("history")?;
        writer.lock()?;
        gate.reap_waiters();
        // Only live tickets matter. A drained queue starts over without a persistent counter.
        let order = gate.queue().last().map_or(1, |t| t.order.saturating_add(1));
        let path = directory.join(holder.pid.to_string());
        let mut file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        file.try_lock()?;
        let waiting = Waiting {
            holder: holder.clone(),
            since: now(),
            order,
            policy: Some(policy),
            reason: reason.to_owned(),
            pressure_at_start,
        };
        sign(&mut file, &waiting)?;
        Ok(Self {
            path,
            file,
            waiting,
        })
    }

    pub(crate) fn update(&mut self, gate: &Gate, reason: &str, sample: Option<Sample>) {
        // No admission decision can see a ticket between truncation and rewrite.
        if self.waiting.reason != reason
            && let Ok(writer) = gate.open("history")
            && writer.try_lock().is_ok()
        {
            reason.clone_into(&mut self.waiting.reason);
            self.waiting.pressure_at_start = sample;
            let _ = sign(&mut self.file, &self.waiting);
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Keep independent outcome flags in the timing record"
)]
struct Timing {
    #[serde(skip_serializing_if = "Option::is_none")]
    exclusion: Option<Exclusion>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    wait_by_reason_ms: BTreeMap<String, u64>,
    finished: u64,
    policy: Policy,
    wait_ms: u64,
    run_ms: u64,
    success: bool,
    joined: bool,
    #[serde(default)]
    same_harness: bool,
    #[serde(default)]
    waited_behind: bool,
    reason: Option<String>,
    sample: Option<Sample>,
}

#[derive(Debug, Serialize)]
pub struct Recent {
    runs: usize,
    failures: usize,
    joined: usize,
    wait_ms: u64,
    run_ms: u64,
    last: Timing,
}

impl Gate {
    pub(crate) fn queue(&self) -> Vec<Waiting> {
        let Ok(entries) = fs::read_dir(self.directory.join("waiting")) else {
            return Vec::new();
        };
        let mut queue: Vec<Waiting> = entries
            .flatten()
            .filter_map(|entry| {
                let mut file = File::open(entry.path()).ok()?;
                taken(&file).ok()?.then(|| read(&mut file))?
            })
            .collect();
        queue.sort_by_key(|ticket| ticket.order);
        queue
    }

    /// A stale ticket proves the wait ended before admission, but not when or why.
    /// Call only under the history lock so each interrupted waiter counts once.
    fn reap_waiters(&self) {
        let Ok(entries) = fs::read_dir(self.directory.join("waiting")) else {
            return;
        };
        let mut count = 0;
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().parse::<u32>().is_ok()
                && let Ok(mut file) = File::open(entry.path())
                && file.try_lock().is_ok()
                && read::<Waiting>(&mut file).is_some()
                && fs::remove_file(entry.path()).is_ok()
            {
                count += 1;
            }
        }
        if count > 0 {
            let _ = self.append(now(), &Event::Interrupted { count });
        }
    }

    fn history(&self) -> Vec<Timing> {
        fs::read(self.directory.join("timings.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub(crate) fn recent(&self) -> Option<Recent> {
        let mut runs = self.history();
        Some(Recent {
            runs: runs.len(),
            failures: runs.iter().filter(|r| !r.success).count(),
            joined: runs.iter().filter(|r| r.joined).count(),
            wait_ms: runs.iter().map(|r| r.wait_ms).sum(),
            run_ms: runs.iter().map(|r| r.run_ms).sum(),
            last: runs.pop()?,
        })
    }

    fn record(&self, timing: Timing, finished_ms: u64) -> io::Result<()> {
        let writer = self.open("history")?;
        writer.lock()?;
        self.reap_waiters();
        let event = Event::Completed(Completion {
            finished_ms,
            exclusion: timing.exclusion,
            wait_by_reason_ms: timing.wait_by_reason_ms.clone(),
            policy: timing.policy,
            wait_ms: timing.wait_ms,
            run_ms: timing.run_ms,
            success: timing.success,
            joined: timing.joined,
            same_harness: timing.same_harness,
            waited_behind: timing.waited_behind,
            reason: timing.reason.clone(),
        });
        let _ = self.append(timing.finished, &event);
        let mut runs = self.history();
        runs.drain(..runs.len().saturating_sub(39));
        runs.push(timing);
        replace(
            &self.directory.join("timings.json"),
            &serde_json::to_vec(&runs)?,
        )
    }
}

pub(crate) struct Measurement {
    pub exclusion: Option<Exclusion>,
    pub wait_by_reason_ms: BTreeMap<String, u64>,
    pub gate: Gate,
    pub policy: Policy,
    pub wait: Duration,
    pub joined: bool,
    pub same_harness: bool,
    pub waited_behind: bool,
    pub reason: Option<&'static str>,
    /// What the last look at the gate gave as the reason.
    pub glimpse: Option<&'static str>,
    pub sample: Option<Sample>,
}

impl Measurement {
    pub(crate) fn finish(&self, finished: SystemTime, elapsed: Duration, success: bool) {
        let millis = |d: Duration| u64::try_from(d.as_millis()).unwrap_or(u64::MAX);
        let ended = finished.duration_since(UNIX_EPOCH).unwrap_or_default();
        let _ = self.gate.record(
            Timing {
                exclusion: self.exclusion,
                wait_by_reason_ms: self.wait_by_reason_ms.clone(),
                finished: ended.as_secs(),
                policy: self.policy,
                wait_ms: millis(self.wait),
                run_ms: millis(elapsed),
                success,
                joined: self.joined,
                same_harness: self.same_harness,
                waited_behind: self.waited_behind,
                reason: self.reason.map(str::to_owned),
                sample: self.sample,
            },
            millis(ended),
        );
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

//! A short sample at admission. Keep the single turn when host figures would overstate capacity.

use std::fs;
use std::path::Path;
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Sample {
    pub processors: usize,
    pub busy_percent: u64,
    pub available_mib: u64,
}

impl Sample {
    pub fn take() -> Result<Self, &'static str> {
        let processors = thread::available_parallelism()
            .map_err(|_| "CPU count unknown")?
            .get();
        if processors < 4 {
            return Err("fewer than 4 processors");
        }
        Self::measure(processors, Duration::from_millis(150)).ok_or("capacity unknown")
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn one_second() -> Option<Self> {
        Self::measure(
            thread::available_parallelism().ok()?.get(),
            Duration::from_secs(1),
        )
    }

    fn measure(processors: usize, interval: Duration) -> Option<Self> {
        let (first, count) = ticks(&fs::read_to_string("/proc/stat").ok()?)?;
        // /proc/stat covers the whole host, even in a cpuset or under a CPU quota.
        if count != processors {
            return None;
        }
        let memory = fs::read_to_string("/proc/meminfo").ok()?;
        let available_mib = memory_limit(memory_mib(&memory, "MemAvailable:")?)?;
        thread::sleep(interval);
        let (last, _) = ticks(&fs::read_to_string("/proc/stat").ok()?)?;
        Some(Self {
            processors,
            busy_percent: first.busy_until(&last)?,
            available_mib,
        })
    }

    pub fn pressure(self) -> Option<&'static str> {
        match (self.processors, self.busy_percent, self.available_mib) {
            (0..4, _, _) => Some("fewer than 4 processors"),
            (_, 51.., _) => Some("CPU busy"),
            (_, _, 0..4096) => Some("low memory"),
            _ => None,
        }
    }
}

struct Ticks {
    total: u64,
    idle: u64,
}

impl Ticks {
    fn busy_until(&self, later: &Self) -> Option<u64> {
        let total = later.total.checked_sub(self.total)?;
        let idle = later.idle.checked_sub(self.idle)?;
        total
            .checked_sub(idle)?
            .checked_mul(100)?
            .checked_div(total)
    }
}

fn ticks(stat: &str) -> Option<(Ticks, usize)> {
    let mut lines = stat.lines();
    let mut fields = lines.next()?.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    // Guest ticks already count as user time. I/O wait is not spare capacity.
    let mut total = 0_u64;
    let mut idle = 0;
    for index in 0..8 {
        let ticks = fields.next()?.parse::<u64>().ok()?;
        total = total.checked_add(ticks)?;
        if index == 3 {
            idle = ticks;
        }
    }
    let count = lines.take_while(|line| line.starts_with("cpu")).count();
    Some((Ticks { total, idle }, count))
}

fn memory_mib(memory: &str, field: &str) -> Option<u64> {
    let value = memory.lines().find_map(|line| line.strip_prefix(field))?;
    Some(value.split_whitespace().next()?.parse::<u64>().ok()? / 1024)
}

/// Account for the process's cgroup and its parents, including a container's own root.
fn memory_limit(mut available: u64) -> Option<u64> {
    let groups = fs::read_to_string("/proc/self/cgroup").ok()?;
    let group = groups.lines().find_map(|line| line.strip_prefix("0::/"))?;
    if group.contains("..") {
        return None;
    }
    let root = Path::new("/sys/fs/cgroup");
    for path in root
        .join(group)
        .ancestors()
        .take_while(|p| p.starts_with(root))
    {
        if path == root && !path.join("memory.max").try_exists().ok()? {
            break;
        }
        let limit = fs::read_to_string(path.join("memory.max")).ok()?;
        if limit.trim() != "max" {
            let current = fs::read_to_string(path.join("memory.current")).ok()?;
            let free = limit
                .trim()
                .parse::<u64>()
                .ok()?
                .saturating_sub(current.trim().parse().ok()?);
            available = available.min(free / (1024 * 1024));
        }
    }
    Some(available)
}

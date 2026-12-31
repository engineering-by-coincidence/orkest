//! A short sample at admission. Keep the single turn when host figures would overstate capacity.

#[cfg(any(target_os = "macos", test))]
pub(super) mod mac;
#[cfg(not(target_os = "macos"))]
mod procfs;

use std::thread;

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
        Self::take_host(processors)
    }

    // Reserve two logical CPUs for a focused job, with a 20% idle floor on large hosts.
    pub fn pressure(self) -> Option<&'static str> {
        self.admission(false)
    }

    pub(super) fn admission(self, broad: bool) -> Option<&'static str> {
        let idle = 100_u64.saturating_sub(self.busy_percent);
        let spare = idle.saturating_mul(self.processors as u64);
        match (self.processors, self.busy_percent, self.available_mib) {
            (0..4, _, _) => Some("fewer than 4 processors"),
            (..12, _, _) if broad => Some("fewer than 12 processors"),
            (_, _, ..12288) if broad => Some("low memory"),
            _ if broad && (idle < 50 || spare < 800) => Some("CPU busy"),
            _ if idle < 20 || spare < 200 => Some("CPU busy"),
            (_, _, 0..4096) => Some("low memory"),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Sample;

    #[test]
    fn scale_with_idle_processors_and_keep_reserves() {
        let pressure = |processors, busy_percent, available_mib, broad| {
            Sample {
                processors,
                busy_percent,
                available_mib,
            }
            .admission(broad)
        };
        assert_eq!(pressure(8, 75, 4096, false), None);
        assert_eq!(pressure(8, 76, 4096, false), Some("CPU busy"));
        assert_eq!(pressure(24, 80, 4096, false), None);
        assert_eq!(pressure(24, 81, 4096, false), Some("CPU busy"));
        assert_eq!(
            pressure(8, 0, 16384, true),
            Some("fewer than 12 processors")
        );
        assert_eq!(pressure(12, 34, 16384, true), Some("CPU busy"));
        assert_eq!(pressure(12, 33, 16384, true), None);
        assert_eq!(pressure(24, 50, 12287, true), Some("low memory"));
        assert_eq!(pressure(24, 51, 16384, true), Some("CPU busy"));
    }
}

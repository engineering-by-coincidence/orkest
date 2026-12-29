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

    pub fn pressure(self) -> Option<&'static str> {
        match (self.processors, self.busy_percent, self.available_mib) {
            (0..4, _, _) => Some("fewer than 4 processors"),
            (_, 51.., _) => Some("CPU busy"),
            (_, _, 0..4096) => Some("low memory"),
            _ => None,
        }
    }
}

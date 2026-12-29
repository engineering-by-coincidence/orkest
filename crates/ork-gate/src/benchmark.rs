//! Wait for a sustained lull while holding the exclusive turn. A single idle tick is misleading.

use std::io;
use std::time::{Duration, Instant};

use crate::{Gate, Policy, Quiet};

const LIMIT: Duration = Duration::from_secs(30);
const WINDOW: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    Normal(Policy),
    Benchmark,
    Urgent,
}

impl From<Policy> for Plan {
    fn from(policy: Policy) -> Self {
        Self::Normal(policy)
    }
}

impl Plan {
    pub fn policy(self) -> Policy {
        match self {
            Self::Normal(policy) => policy,
            Self::Benchmark | Self::Urgent => Policy::Exclusive,
        }
    }

    pub fn check(self, gate: &Gate) -> io::Result<()> {
        match gate.quiet() {
            Ok(None) => Ok(()),
            Ok(Some(Quiet::Urgent)) if self == Self::Urgent => Ok(()),
            Ok(Some(quiet)) => Err(defer(quiet.reason())),
            Err(error)
                if error.kind() == io::ErrorKind::NotADirectory
                    && matches!(self, Self::Normal(_)) =>
            {
                Ok(())
            }
            Err(error) => Err(defer(format!("cannot verify quiet state: {error}"))),
        }
    }

    pub(super) fn waiting(self, gate: &Gate, start: Instant) -> io::Result<()> {
        self.check(gate)?;
        if !matches!(self, Self::Normal(_)) && start.elapsed() >= LIMIT {
            return Err(defer("gate still occupied after 30s"));
        }
        Ok(())
    }

    pub(super) fn settle(self, gate: &Gate, start: Instant) -> io::Result<()> {
        self.check(gate)?;
        if matches!(self, Self::Normal(_)) {
            return Ok(());
        }
        let sampling = gate.open("sampling")?;
        sampling.try_lock()?;
        let samples = std::iter::from_fn(|| {
            if start.elapsed() + Duration::from_secs(1) > LIMIT {
                return None;
            }
            let result = pressure();
            Some(self.check(gate).and(result))
        });
        settle(samples)
    }
}

fn defer(reason: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::WouldBlock, reason.into())
}

fn settle(samples: impl Iterator<Item = io::Result<Option<String>>>) -> io::Result<()> {
    let mut consecutive = 0;
    let mut reason = "gate occupied".to_owned();
    for sample in samples {
        if let Some(pressure) = sample? {
            reason = pressure;
            consecutive = 0;
        } else {
            consecutive += 1;
            if consecutive == WINDOW {
                return Ok(());
            }
        }
    }
    Err(defer(format!("no quiet window within 30s ({reason})")))
}

#[cfg(not(target_os = "macos"))]
fn pressure() -> io::Result<Option<String>> {
    let sample = crate::Sample::one_second().ok_or_else(|| defer("host load unavailable"))?;
    Ok(if sample.available_mib < 4096 {
        Some(format!("only {} MiB available", sample.available_mib))
    } else {
        cpu_pressure(sample.busy_percent)
    })
}

fn cpu_pressure(busy: u64) -> Option<String> {
    (busy > 20).then(|| format!("CPU {busy}% busy"))
}

#[cfg(target_os = "macos")]
fn pressure() -> io::Result<Option<String>> {
    use crate::capacity::mac::{Load, load};

    Ok(match load().map_err(defer)? {
        Load::Busy(busy) => cpu_pressure(busy),
        Load::MemoryPressure => Some("memory pressure".to_owned()),
    })
}

#[cfg(test)]
mod tests {
    use super::{cpu_pressure, settle};

    #[test]
    fn brief_lulls_do_not_qualify_and_pressure_resets_the_window() {
        let run = |ticks: &[u64]| settle(ticks.iter().map(|busy| Ok(cpu_pressure(*busy))));
        assert!(run(&[0, 20, 21, 5, 5]).is_err());
        assert!(run(&[50, 10, 19, 20]).is_ok());
        assert!(settle(std::iter::once(Err(std::io::Error::other("unavailable")))).is_err());
    }
}

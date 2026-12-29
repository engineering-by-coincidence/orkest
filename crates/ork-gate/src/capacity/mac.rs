//! Both admissions use the second one-second interval. The first report averages since boot.

#[cfg(target_os = "macos")]
use std::process::Command;

use super::Sample;

#[derive(Clone, Copy)]
pub(crate) enum Load {
    Busy(u64),
    MemoryPressure,
}

#[cfg(target_os = "macos")]
pub(crate) fn load() -> Result<Load, &'static str> {
    let top = Command::new("/usr/bin/top")
        .args(["-l", "2", "-s", "1", "-n", "0"])
        .env("LC_ALL", "C")
        .output()
        .map_err(|_| "CPU load unavailable")?;
    let memory = Command::new("/usr/sbin/sysctl")
        .args(["-n", "kern.memorystatus_vm_pressure_level"])
        .output()
        .map_err(|_| "memory pressure unavailable")?;
    if !top.status.success() || !memory.status.success() {
        return Err("host load unavailable");
    }
    parse(
        std::str::from_utf8(&top.stdout).map_err(|_| "CPU load unavailable")?,
        memory.stdout.trim_ascii(),
    )
}

fn parse(top: &str, pressure: &[u8]) -> Result<Load, &'static str> {
    match pressure {
        b"1" => busy(top).map(Load::Busy).ok_or("CPU load unavailable"),
        b"2" | b"4" => Ok(Load::MemoryPressure),
        _ => Err("memory pressure unavailable"),
    }
}

fn busy(top: &str) -> Option<u64> {
    let idle = top
        .lines()
        .filter(|line| line.starts_with("CPU usage:"))
        .nth(1)?
        .trim_end()
        .strip_suffix("% idle")?
        .split_whitespace()
        .next_back()?;
    let (whole, fraction) = idle.split_once('.').unwrap_or((idle, "0"));
    let whole = whole.parse::<u64>().ok()?;
    if fraction.is_empty()
        || !fraction
            .bytes()
            .all(|b| b.is_ascii_digit() && (whole < 100 || b == b'0'))
    {
        return None;
    }
    100_u64.checked_sub(whole)
}

#[cfg(target_os = "macos")]
impl Sample {
    pub(super) fn take_host(processors: usize) -> Result<Self, &'static str> {
        let cpu = load()?;
        let values = Command::new("/usr/sbin/sysctl")
            .args([
                "-n",
                "hw.pagesize",
                "vm.page_free_count",
                "vm.page_pageable_external_count",
                "vm.vm_page_free_target",
            ])
            .output()
            .map_err(|_| "capacity unknown")?;
        if !values.status.success() {
            return Err("capacity unknown");
        }
        let memory = std::str::from_utf8(&values.stdout).map_err(|_| "capacity unknown")?;
        sample(processors, cpu, memory)
    }
}

fn sample(processors: usize, cpu: Load, memory: &str) -> Result<Sample, &'static str> {
    let Load::Busy(busy_percent) = cpu else {
        return Err("memory pressure");
    };
    let available_mib = available(memory).ok_or("capacity unknown")?;
    Ok(Sample {
        processors,
        busy_percent,
        available_mib,
    })
}

/// Count free and pageable file cache once, leaving the kernel's reserve intact.
/// Inactive pages may be anonymous or already included in the file cache.
fn available(memory: &str) -> Option<u64> {
    let mut values = memory.lines().map(|s| s.trim().parse::<u64>().ok());
    let bytes = values.next()??;
    let free = values.next()??;
    let cache = values.next()??;
    let reserve = values.next()??;
    if !matches!(bytes, 4096 | 16384) || values.next().is_some() {
        return None;
    }
    Some(
        free.checked_add(cache)?
            .saturating_sub(reserve)
            .checked_mul(bytes)?
            / (1024 * 1024),
    )
}

#[cfg(test)]
mod tests {
    use super::{available, parse, sample};

    const TOP: &str =
        "CPU usage: 99.0% user, 0% sys, 1% idle\nCPU usage: 5% user, 2% sys, 93.0% idle  ";
    const MEMORY: &str = "16384\n65000\n201144\n4000\n";

    #[test]
    fn mac_load_requires_the_second_interval() {
        let load = parse(TOP, b"1").unwrap();
        let read = sample(4, load, MEMORY).unwrap();
        assert_eq!(read.busy_percent, 7);
        assert_eq!(read.available_mib, 4096);
        assert_eq!(read.pressure(), None);
        for idle in ["49.9", "50.0"] {
            let cpu = parse(&TOP.replace("93.0", idle), b"1").unwrap();
            assert_eq!(
                sample(4, cpu, MEMORY).unwrap().pressure().is_some(),
                idle == "49.9"
            );
        }
        for broken in ["", "101", "100.1", "87.x"] {
            assert!(parse(&TOP.replace("93.0", broken), b"1").is_err());
        }
        assert!(parse("CPU usage: 1% user, 2% sys, 97.0% idle", b"1").is_err());
    }

    #[test]
    fn mac_requires_readable_memory_and_normal_pressure() {
        for level in [b"2", b"4"] {
            assert_eq!(
                sample(8, parse(TOP, level).unwrap(), MEMORY).unwrap_err(),
                "memory pressure"
            );
        }
        assert!(parse(TOP, b"0").is_err());
        assert_eq!(available("4096\n100\n1048575\n100"), Some(4095));
        assert_eq!(available("16384\n0\n10\n11"), Some(0));
        for bad in [
            "4096\n80\n20",
            "1\n1\n1\n1",
            "4096\n18446744073709551615\n1\n0",
            "4096\n5\n?\n3",
        ] {
            assert_eq!(available(bad), None);
        }
    }
}

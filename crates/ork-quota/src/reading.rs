//! Public readings, with pace fixed at the time of their successful answer.

use ork_harness::usage::{Credits, Window as Allowance};
use serde::Serialize;

use crate::{Account, Saved};

#[derive(Serialize)]
pub struct Reading {
    #[serde(flatten)]
    pub account: Account,
    pub plan: Option<String>,
    pub read: Option<u64>,
    pub problem: Option<String>,
    pub pools: Vec<Pool>,
    pub credits: Option<Credits>,
}

#[derive(Serialize)]
pub struct Pool {
    pub name: Option<String>,
    pub windows: Vec<Window>,
}

#[derive(Serialize)]
pub struct Window {
    #[serde(flatten)]
    pub allowance: Allowance,
    pub pace: Option<f64>,
}

impl From<&Saved> for Reading {
    fn from(saved: &Saved) -> Self {
        Self {
            account: saved.account.clone(),
            plan: saved.usage.plan.clone(),
            read: saved.read,
            problem: saved.problem.clone(),
            credits: saved.usage.credits.clone(),
            pools: saved
                .usage
                .pools
                .iter()
                .map(|pool| Pool {
                    name: pool.name.clone(),
                    windows: pool
                        .windows
                        .iter()
                        .map(|window| Window {
                            allowance: window.clone(),
                            pace: saved.read.and_then(|read| pace(window, read)),
                        })
                        .collect(),
                })
                .collect(),
        }
    }
}

/// Points above or below even use. Tiny windows do not have a meaningful pace.
pub fn pace(window: &Allowance, read: u64) -> Option<f64> {
    let minutes = window.minutes.filter(|minutes| *minutes >= 1440)?;
    let duration = u64::from(minutes) * 60;
    let remaining = window.resets?.saturating_sub(read).min(duration);
    // Dividing before conversion would lose the fractional part. Both are durations, not epochs.
    let remaining = u32::try_from(remaining).ok()?;
    Some(window.left - f64::from(remaining) / (f64::from(minutes) * 60.0) * 100.0)
}

#[cfg(test)]
mod tests {
    use super::pace;
    use ork_harness::usage::Window;

    #[test]
    fn pace_compares_quota_and_time_at_the_reading() {
        let mut window = Window {
            name: "daily".into(),
            minutes: Some(1440),
            left: 70.0,
            resets: Some(86400),
        };
        assert_eq!(pace(&window, 43200), Some(20.0));
        assert_eq!(pace(&window, 0), Some(-30.0));
        assert_eq!(pace(&window, 90000), Some(70.0));
        window.resets = Some(200_000);
        assert_eq!(pace(&window, 0), Some(-30.0));
        window.minutes = Some(300);
        assert_eq!(pace(&window, 0), None);
        window.minutes = Some(10080);
        window.resets = None;
        assert_eq!(pace(&window, 0), None);
    }
}

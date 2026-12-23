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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaceNote {
    RunsOutEarly,
    ExpiresUnused(u8),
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
                        .map(|window| {
                            let mut allowance = window.clone();
                            allowance.left = tenth(allowance.left.clamp(0.0, 100.0));
                            let pace = saved.read.and_then(|read| pace(&allowance, read));
                            Window { allowance, pace }
                        })
                        .collect(),
                })
                .collect(),
        }
    }
}

impl Window {
    /// What the pace means for the user at `now`, when the window still has quota left.
    pub fn pace_note(&self, read: Option<u64>, now: u64) -> Option<PaceNote> {
        if self.allowance.left <= 0.0 {
            return None;
        }
        let pace = self.pace?;
        if pace <= -10.0 {
            return Some(PaceNote::RunsOutEarly);
        }
        if pace < 15.0 {
            return None;
        }
        let minutes = self.allowance.minutes.filter(|minutes| *minutes >= 1440)?;
        let duration = u64::from(minutes) * 60;
        let resets = self.allowance.resets?;
        if resets.saturating_sub(now).min(duration) * 5 >= duration {
            return None;
        }
        let remaining_at_read = resets.saturating_sub(read?).min(duration);
        let elapsed = u32::try_from(duration.saturating_sub(remaining_at_read)).ok()?;
        if elapsed == 0 {
            return None;
        }
        let duration_secs = u32::try_from(duration).ok()?;
        let used = (100.0 - self.allowance.left).clamp(0.0, 100.0);
        let projected_used = used * (f64::from(duration_secs) / f64::from(elapsed));
        let unused = (100.0 - projected_used).clamp(0.0, 100.0).round();
        let whole = (0u8..=100).find(|n| f64::from(*n) >= unused).unwrap_or(100);
        Some(PaceNote::ExpiresUnused(whole))
    }
}

/// Points above or below even use, rounded to at most one decimal. Tiny windows have no pace.
pub fn pace(window: &Allowance, read: u64) -> Option<f64> {
    let minutes = window.minutes.filter(|minutes| *minutes >= 1440)?;
    let duration = u64::from(minutes) * 60;
    let remaining = window.resets?.saturating_sub(read).min(duration);
    // Dividing before conversion would lose the fractional part. Both are durations, not epochs.
    let remaining = u32::try_from(remaining).ok()?;
    let even = f64::from(remaining) / (f64::from(minutes) * 60.0) * 100.0;
    Some(tenth(window.left - even))
}

fn tenth(value: f64) -> f64 {
    (value * 10.0).round() / 10.0 + 0.0
}

#[cfg(test)]
mod tests {
    use super::{PaceNote, Window as ReadingWindow, pace};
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

    #[test]
    fn pace_and_window_left_serialize_with_at_most_one_decimal() {
        for tenths in -1000i32..=1000 {
            let value = super::tenth(f64::from(tenths) / 10.0 + 0.004);
            let encoded = serde_json::to_string(&value).unwrap();
            assert!(!encoded.starts_with("-0.0"), "{encoded}");
            if let Some((_, decimals)) = encoded.split_once('.') {
                assert!(decimals.len() <= 1, "{tenths} -> {encoded}");
            }
        }
    }

    #[test]
    fn pace_notes_interpret_early_exhaustion_and_expiring_unused_quota() {
        let make = |left: f64, read: u64, resets: u64| {
            let allowance = Window {
                name: "weekly".into(),
                minutes: Some(10080),
                left,
                resets: Some(resets),
            };
            ReadingWindow {
                pace: pace(&allowance, read),
                allowance,
            }
        };
        let week = 604_800u64;
        assert_eq!(
            make(50.0, week / 10, week).pace_note(Some(week / 10), week / 10),
            Some(PaceNote::RunsOutEarly)
        );
        // Used-up windows say nothing about pace even when pace <= -10.
        assert_eq!(
            make(0.0, week / 2, week).pace_note(Some(week / 2), week / 2),
            None
        );
        // 15+ points above even use, but >= 1/5 of the week remains: nothing.
        let four_fifths = week * 4 / 5;
        assert_eq!(
            make(60.0, four_fifths, week).pace_note(Some(four_fifths), four_fifths),
            None
        );
        // Less than 1/5 of the week remains (90% elapsed), 55% left -> 45% used -> 50% unused.
        let nine_tenths = week * 9 / 10;
        assert_eq!(
            make(55.0, nine_tenths, week).pace_note(Some(nine_tenths), nine_tenths),
            Some(PaceNote::ExpiresUnused(50))
        );
        // 100% left near rollover projects 100% expiring unused.
        assert_eq!(
            make(100.0, nine_tenths, week).pace_note(Some(nine_tenths), nine_tenths),
            Some(PaceNote::ExpiresUnused(100))
        );
        // Less than 15 points above even use near rollover: nothing.
        assert_eq!(
            make(24.0, nine_tenths, week).pace_note(Some(nine_tenths), nine_tenths),
            None
        );
    }
}

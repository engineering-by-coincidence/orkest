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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Exhausted {
    pub window: String,
    pub resets: Option<u64>,
    pub has_credits: bool,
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

impl Pool {
    /// Whether this pool limits `model`: unnamed pools count for every model, and named pools
    /// count when one of their words is part of `model`, whatever the case.
    pub fn counts_for(&self, model: &str) -> bool {
        let Some(name) = self.name.as_deref().filter(|name| !name.trim().is_empty()) else {
            return true;
        };
        let model = model.to_lowercase();
        name.split(|letter: char| !letter.is_alphanumeric() && letter != '-' && letter != '.')
            .map(|word| word.trim_matches(['-', '.']))
            .filter(|word| word.chars().any(char::is_alphabetic))
            .map(str::to_lowercase)
            .filter(|word| !matches!(word.as_str(), "and" | "or"))
            .any(|word| model.contains(&word))
    }
}

impl Reading {
    /// Which allowance of this account is used up for `model` at `now`, if a fresh reading says
    /// so. Unknown or failed readings refuse nothing.
    pub fn used_up(&self, model: &str, now: u64) -> Option<Exhausted> {
        if self.read.is_none() || self.problem.is_some() {
            return None;
        }
        if self.account.harness == "kiro" {
            let credits = self.credits.as_ref().filter(|it| !it.unlimited)?;
            return (credits.left? <= 0.0).then(|| Exhausted {
                window: "credits".to_owned(),
                resets: credits.resets.filter(|reset| *reset > now),
                has_credits: false,
            });
        }
        let exhausted = self
            .pools
            .iter()
            .filter(|pool| pool.counts_for(model))
            .flat_map(|pool| pool.windows.iter().map(move |window| (pool, window)))
            .filter(|(_, window)| {
                window.allowance.left < 0.5
                    && window.allowance.resets.is_none_or(|reset| reset > now)
            })
            .max_by_key(|(_, window)| window.allowance.resets.unwrap_or(0));
        let (pool, window) = exhausted?;
        let name = pool.name.as_deref().filter(|name| !name.trim().is_empty());
        let label = name.map_or_else(
            || window.allowance.name.clone(),
            |pool| format!("{pool} {}", window.allowance.name),
        );
        let has_credits = self.account.harness == "codex"
            && self
                .credits
                .as_ref()
                .is_some_and(|it| it.unlimited || it.left.is_some_and(|left| left > 0.0));
        Some(Exhausted {
            window: label,
            resets: window.allowance.resets,
            has_credits,
        })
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

    #[test]
    fn unnamed_and_matching_named_pools_count_for_a_model() {
        let pool = |name: Option<&str>| super::Pool {
            name: name.map(str::to_owned),
            windows: Vec::new(),
        };
        assert!(pool(None).counts_for("claude-opus-4-6"));
        assert!(pool(Some("Fable")).counts_for("claude-fable-5"));
        assert!(!pool(Some("Fable")).counts_for("claude-opus-4-6"));
        assert!(pool(Some("Gemini Models")).counts_for("gemini-4-carbon-high"));
        assert!(!pool(Some("Gemini Models")).counts_for("claude-sonnet-4-6"));
        assert!(pool(Some("Claude & GPT-OSS")).counts_for("claude-sonnet-4-6"));
        assert!(pool(Some("Claude & GPT-OSS")).counts_for("gpt-oss-120b-medium"));
        assert!(!pool(Some("Claude & GPT-OSS")).counts_for("gpt-6-sol"));
        assert!(pool(Some("GPT-5.3-Codex-Spark")).counts_for("gpt-5.3-codex-spark"));
        assert!(!pool(Some("GPT-5.3-Codex-Spark")).counts_for("gpt-6-sol"));
    }

    #[test]
    fn used_up_checks_matching_pools_half_percent_threshold_and_resets() {
        use super::{Exhausted, Pool, Reading};
        use crate::Account;
        use ork_harness::usage::Credits;

        let window = |name: &str, left: f64, resets: Option<u64>| ReadingWindow {
            allowance: Window {
                name: name.into(),
                minutes: Some(300),
                left,
                resets,
            },
            pace: None,
        };
        let mut reading = Reading {
            account: Account {
                harness: "codex".into(),
                account: "/u/.codex".into(),
                name: "Codex".into(),
            },
            plan: None,
            read: Some(100),
            problem: None,
            pools: vec![
                Pool {
                    name: None,
                    windows: vec![window("5h", 0.5, Some(500))],
                },
                Pool {
                    name: Some("Fable".into()),
                    windows: vec![window("weekly", 0.0, Some(900))],
                },
            ],
            credits: None,
        };
        assert_eq!(reading.used_up("gpt-6-sol", 200), None);
        assert_eq!(
            reading.used_up("claude-fable-5", 200),
            Some(Exhausted {
                window: "Fable weekly".into(),
                resets: Some(900),
                has_credits: false,
            })
        );
        assert_eq!(reading.used_up("claude-fable-5", 900), None);

        reading.pools[0].windows[0].allowance.left = 0.4;
        reading.credits = Some(Credits {
            left: Some(12.5),
            currency: None,
            unlimited: false,
            resets: None,
        });
        assert_eq!(
            reading.used_up("gpt-6-sol", 200),
            Some(Exhausted {
                window: "5h".into(),
                resets: Some(500),
                has_credits: true,
            })
        );
        reading.problem = Some("offline".into());
        assert_eq!(reading.used_up("gpt-6-sol", 200), None);
    }

    #[test]
    fn kiro_is_used_up_only_when_bounded_credits_reach_zero() {
        use super::{Exhausted, Reading};
        use crate::Account;
        use ork_harness::usage::Credits;

        let make = |left: Option<f64>, unlimited: bool| Reading {
            account: Account {
                harness: "kiro".into(),
                account: "/u/.kiro".into(),
                name: "Kiro".into(),
            },
            plan: None,
            read: Some(100),
            problem: None,
            pools: Vec::new(),
            credits: Some(Credits {
                left,
                currency: None,
                unlimited,
                resets: Some(800),
            }),
        };
        assert_eq!(make(Some(0.01), false).used_up("auto", 200), None);
        assert_eq!(make(None, true).used_up("auto", 200), None);
        assert_eq!(
            make(Some(0.0), false).used_up("auto", 200),
            Some(Exhausted {
                window: "credits".into(),
                resets: Some(800),
                has_credits: false,
            })
        );
    }
}

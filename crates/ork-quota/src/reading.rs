//! Public readings, with pace fixed at the time of their successful answer.

#[cfg(test)]
mod tests;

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
    pub banked_resets: Option<u64>,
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

/// The slice of an account's reading that applies to one model, free of account names and paths.
#[derive(Clone, Debug, Serialize)]
pub struct ForModel {
    pub read: u64,
    pub windows: Vec<ModelWindow>,
    pub credits: Option<ModelCredits>,
}

/// Credit balance carried on `ork.quota`, without breakdown parts or spending totals.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ModelCredits {
    pub left: Option<f64>,
    pub currency: Option<String>,
    pub unlimited: bool,
    pub resets: Option<u64>,
}

/// One quota window that counts for a model.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ModelWindow {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool: Option<String>,
    pub name: String,
    pub minutes: Option<u32>,
    pub left: f64,
    pub resets: Option<u64>,
}

impl From<&Saved> for Reading {
    fn from(saved: &Saved) -> Self {
        Self {
            account: saved.account.clone(),
            plan: saved.usage.plan.clone(),
            read: saved.read,
            problem: saved.problem.clone(),
            credits: saved.usage.credits.clone(),
            banked_resets: saved.usage.banked_resets,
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

    /// Cuts this reading down to the pools that count for `model`, shortest window first.
    pub fn for_model(&self, model: Option<&str>) -> Option<ForModel> {
        let read = self.read?;
        let model = model.unwrap_or_default();
        let mut windows: Vec<ModelWindow> = self
            .pools
            .iter()
            .filter(|pool| pool.counts_for(model))
            .flat_map(|pool| {
                let pool_name = pool
                    .name
                    .as_deref()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned);
                pool.windows.iter().map(move |window| ModelWindow {
                    pool: pool_name.clone(),
                    name: window.allowance.name.clone(),
                    minutes: window.allowance.minutes,
                    left: window.allowance.left,
                    resets: window.allowance.resets,
                })
            })
            .collect();
        windows.sort_by_key(|window| window.minutes.unwrap_or(u32::MAX));
        if windows.is_empty() && self.credits.is_none() {
            return None;
        }
        Some(ForModel {
            read,
            windows,
            credits: self.credits.as_ref().map(|credits| ModelCredits {
                left: credits.left,
                currency: credits.currency.clone(),
                unlimited: credits.unlimited,
                resets: credits.resets,
            }),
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

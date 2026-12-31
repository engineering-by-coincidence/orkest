//! Explain an existing decision without putting command text or environment values in history.
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{Plan, Policy, policy::sensitive};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Exclusion {
    Benchmark,
    Explicit,
    SharedResource,
    Sensitive,
    Unverified,
}

impl Plan {
    pub fn exclusion(self, words: &[String], explicit: bool, shared: bool) -> Option<Exclusion> {
        if self.policy() != Policy::Exclusive {
            return None;
        }
        Some(if matches!(self, Self::Benchmark | Self::Urgent) {
            Exclusion::Benchmark
        } else if explicit {
            Exclusion::Explicit
        } else if shared
            || words
                .iter()
                .any(|arg| arg == "--target-dir" || arg.starts_with("--target-dir="))
        {
            Exclusion::SharedResource
        } else if words.iter().skip(1).any(|arg| sensitive(arg)) {
            Exclusion::Sensitive
        } else {
            Exclusion::Unverified
        })
    }
}

impl fmt::Display for Exclusion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Benchmark => "benchmark",
            Self::Explicit => "requested --exclusive",
            Self::SharedResource => "shared resource setting",
            Self::Sensitive => "sensitive workload marker",
            Self::Unverified => "command or script not verified for sharing",
        })
    }
}

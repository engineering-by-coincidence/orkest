//! Compare completed commands in UTC windows. Percentiles use nearest rank.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Serialize;

use super::{Completion, DAY, Exclusion, KEEP, Policy};

#[derive(Serialize)]
pub struct Report {
    unreadable_records: usize,
    periods: Vec<Period>,
    daily: Vec<Period>,
}

#[derive(Serialize)]
struct Period {
    label: &'static str,
    start_utc_s: u64,
    end_exclusive_utc_s: u64,
    active_days: usize,
    interrupted_waiters: usize,
    waited_behind: usize,
    overlap_ms: u64,
    all: Outcomes,
    shared: Outcomes,
    same_harness: Outcomes,
    focused_shared: Outcomes,
    primary_shared: Outcomes,
    focused_queued: Outcomes,
    focused_no_queue: Outcomes,
    primary: Outcomes,
    primary_with_check: Outcomes,
    primary_without_check: Outcomes,
    exclusive: Outcomes,
    blockers: BTreeMap<String, Blocker>,
    wait_by_reason_ms: BTreeMap<String, u64>,
    exclusive_causes: BTreeMap<Exclusion, Usage>,
}

#[derive(Default, Serialize)]
struct Usage {
    runs: usize,
    run_ms: u64,
}

#[derive(Default, Serialize)]
struct Blocker {
    runs: usize,
    wait_ms: u64,
}

#[derive(Serialize)]
struct Outcomes {
    runs: usize,
    failures: usize,
    waits_over_60s: usize,
    total_wait_ms: u64,
    total_run_ms: u64,
    p50_wait_ms: Option<u64>,
    p95_wait_ms: Option<u64>,
    p50_run_ms: Option<u64>,
    p95_run_ms: Option<u64>,
    p50_turnaround_ms: Option<u64>,
    p95_turnaround_ms: Option<u64>,
}

impl Outcomes {
    fn of(rows: &[Completion], include: impl Fn(&Completion) -> bool) -> Self {
        let mut waits = Vec::new();
        let mut durations = Vec::new();
        let mut totals = Vec::new();
        let mut failures = 0;
        for run in rows.iter().filter(|r| include(r)) {
            waits.push(run.wait_ms);
            durations.push(run.run_ms);
            totals.push(run.wait_ms.saturating_add(run.run_ms));
            failures += usize::from(!run.success);
        }
        waits.sort_unstable();
        durations.sort_unstable();
        totals.sort_unstable();
        Self {
            runs: waits.len(),
            failures,
            waits_over_60s: waits.iter().filter(|&&v| v > 60_000).count(),
            total_wait_ms: waits.iter().sum(),
            total_run_ms: durations.iter().sum(),
            p50_wait_ms: percentile(&waits, 50),
            p95_wait_ms: percentile(&waits, 95),
            p50_run_ms: percentile(&durations, 50),
            p95_run_ms: percentile(&durations, 95),
            p50_turnaround_ms: percentile(&totals, 50),
            p95_turnaround_ms: percentile(&totals, 95),
        }
    }
}

fn percentile(sorted: &[u64], rank: usize) -> Option<u64> {
    let n = (sorted.len() * rank).div_ceil(100);
    sorted.get(n.checked_sub(1)?).copied()
}

struct Data<'a> {
    runs: &'a [Completion],
    hosts: Vec<&'a Completion>,
    checks: Vec<(u64, u64)>,
    lost: &'a [(u64, usize)],
}

impl Data<'_> {
    /// The check lock prevents a second primary starting before the check finishes.
    /// Only credit intersections with a recorded host, including across UTC midnight.
    fn overlap(&self, check: &Completion) -> u64 {
        let start = check.start();
        let next = self.hosts.partition_point(|host| host.finished_ms <= start);
        let Some(host) = self.hosts.get(next) else {
            return 0;
        };
        check
            .finished_ms
            .min(host.finished_ms)
            .saturating_sub(start.max(host.start()))
    }

    fn hosted(&self, job: &Completion) -> bool {
        let first = self.checks.partition_point(|(end, _)| *end <= job.start());
        self.checks
            .get(first)
            .is_some_and(|(_, earliest)| *earliest < job.finished_ms)
    }

    fn period(&self, label: &'static str, from: u64, to: u64) -> Period {
        let index = |day| self.runs.partition_point(|r| r.day() < day);
        let rows = self.runs.get(index(from)..index(to)).unwrap_or_default();
        let mut blockers = BTreeMap::<String, Blocker>::new();
        let mut exclusive_causes = BTreeMap::<Exclusion, Usage>::new();
        let mut wait_by_reason_ms = BTreeMap::<String, u64>::new();
        let mut overlap_ms = 0;
        for run in rows {
            if let Some(cause) = run.exclusion {
                let usage = exclusive_causes.entry(cause).or_default();
                usage.runs += 1;
                usage.run_ms = usage.run_ms.saturating_add(run.run_ms);
            }
            for (label, ms) in &run.wait_by_reason_ms {
                let total = wait_by_reason_ms.entry(label.clone()).or_default();
                *total = total.saturating_add(*ms);
            }
            if run.joined {
                overlap_ms += self.overlap(run);
            }
            if let Some(reason) = &run.reason {
                let blocker = blockers.entry(reason.clone()).or_default();
                blocker.runs += 1;
                blocker.wait_ms += run.wait_ms;
            }
        }
        let alone = |r: &Completion| r.policy == Policy::Focused && !r.joined;
        Period {
            label,
            start_utc_s: from * DAY,
            end_exclusive_utc_s: to * DAY,
            active_days: rows
                .iter()
                .map(Completion::day)
                .collect::<BTreeSet<_>>()
                .len(),
            waited_behind: rows.iter().filter(|r| r.waited_behind).count(),
            interrupted_waiters: self
                .lost
                .iter()
                .filter(|(d, _)| (from..to).contains(d))
                .map(|(_, n)| n)
                .sum(),
            overlap_ms,
            all: Outcomes::of(rows, |_| true),
            shared: Outcomes::of(rows, |r| r.joined),
            same_harness: Outcomes::of(rows, |r| r.same_harness),
            focused_shared: Outcomes::of(rows, |r| r.joined && r.policy == Policy::Focused),
            primary_shared: Outcomes::of(rows, |r| r.joined && r.policy == Policy::Primary),
            focused_queued: Outcomes::of(rows, |r| alone(r) && r.reason.is_some()),
            focused_no_queue: Outcomes::of(rows, |r| alone(r) && r.reason.is_none()),
            primary: Outcomes::of(rows, |r| r.policy == Policy::Primary),
            primary_with_check: Outcomes::of(rows, |r| {
                r.policy == Policy::Primary && !r.joined && self.hosted(r)
            }),
            primary_without_check: Outcomes::of(rows, |r| {
                r.policy == Policy::Primary && !r.joined && !self.hosted(r)
            }),
            exclusive: Outcomes::of(rows, |r| r.policy == Policy::Exclusive),
            blockers,
            exclusive_causes,
            wait_by_reason_ms,
        }
    }
}

impl Completion {
    fn day(&self) -> u64 {
        self.finished_ms / 1000 / DAY
    }
}

impl Report {
    pub(super) fn new(
        today: u64,
        mut runs: Vec<Completion>,
        lost: &[(u64, usize)],
        unreadable_records: usize,
    ) -> Self {
        runs.sort_unstable_by_key(|r| r.finished_ms);
        let hosts = runs
            .iter()
            .filter(|r| !r.joined && r.policy != Policy::Exclusive)
            .collect();
        // Peers can finish out of order. Keep the earliest start in each suffix.
        let mut checks: Vec<_> = runs
            .iter()
            .filter(|r| r.joined)
            .map(|r| (r.finished_ms, r.start()))
            .collect();
        let mut earliest = u64::MAX;
        for (_, start) in checks.iter_mut().rev() {
            earliest = earliest.min(*start);
            *start = earliest;
        }
        let data = Data {
            runs: &runs,
            hosts,
            checks,
            lost,
        };
        let end = today + 1;
        let periods = [
            ("Last 7d", 7, 0),
            ("Prior 7d", 14, 7),
            ("Last 30d", 30, 0),
            ("Prior 30d", 60, 30),
            ("Last 90d", KEEP, 0),
        ]
        .map(|(label, from, to)| {
            data.period(label, end.saturating_sub(from), end.saturating_sub(to))
        });
        let daily = (end.saturating_sub(KEEP)..end)
            .map(|day| data.period("day", day, day + 1))
            .filter(|p| p.all.runs > 0 || p.interrupted_waiters > 0)
            .collect();
        Self {
            unreadable_records,
            periods: periods.into(),
            daily,
        }
    }
}

fn duration(ms: u64) -> String {
    match ms {
        0..1000 => format!("{ms}ms"),
        1000..60_000 => format!("{}.{:01}s", ms / 1000, (ms / 100) % 10),
        60_000..3_600_000 => format!("{}m{:02}s", ms / 60_000, (ms / 1000) % 60),
        _ => format!("{}h{:02}m", ms / 3_600_000, (ms / 60_000) % 60),
    }
}

fn value(ms: Option<u64>) -> String {
    ms.map_or_else(|| "-".to_owned(), duration)
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.unreadable_records != 0 {
            writeln!(f, "Skipped {} unreadable records.", self.unreadable_records)?;
        }
        if self.daily.is_empty() {
            return write!(
                f,
                "No gate measurements in the last 90 days. Completed commands appear here automatically."
            );
        }
        writeln!(f, "Local gate activity · UTC days including today")?;
        writeln!(
            f,
            "Window     Days  Runs  Joined  Failed  Lost  Wait p50  Wait p95 Total p95   Overlap"
        )?;
        for p in &self.periods {
            let all = &p.all;
            writeln!(
                f,
                "{:<10} {:>4} {:>5} {:>7} {:>7} {:>5} {:>9} {:>9} {:>9} {:>9}",
                p.label,
                p.active_days,
                all.runs,
                p.shared.runs,
                all.failures,
                p.interrupted_waiters,
                value(all.p50_wait_ms),
                value(all.p95_wait_ms),
                value(all.p95_turnaround_ms),
                duration(p.overlap_ms)
            )?;
        }
        if let Some(month) = self.periods.iter().find(|p| p.label == "Last 30d") {
            month.breakdown(f)?;
        }
        write!(
            f,
            "\nTotal includes waiting and execution. Lost counts interrupted waits.\nOverlap measures concurrent runtime. Actual time saved may differ."
        )
    }
}

impl Period {
    fn breakdown(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "\nLast 30 days          Runs Failed  Wait p50  Wait p95   Run p50   Run p95 Total p95"
        )?;
        for (label, group) in [
            ("Same harness", &self.same_harness),
            ("Focused, shared", &self.focused_shared),
            ("Primary, shared", &self.primary_shared),
            ("Focused, queued", &self.focused_queued),
            ("Focused, no queue", &self.focused_no_queue),
            ("Primary hosting", &self.primary_with_check),
            ("Primary alone", &self.primary_without_check),
            ("Exclusive", &self.exclusive),
        ] {
            writeln!(
                f,
                "{label:<20} {:>5} {:>6} {:>9} {:>9} {:>9} {:>9} {:>9}",
                group.runs,
                group.failures,
                value(group.p50_wait_ms),
                value(group.p95_wait_ms),
                value(group.p50_run_ms),
                value(group.p95_run_ms),
                value(group.p95_turnaround_ms)
            )?;
        }
        if self.waited_behind > 0 {
            writeln!(
                f,
                "\nCompleted commands that waited behind another queued command: {}",
                self.waited_behind
            )?;
        }
        if !self.exclusive_causes.is_empty() {
            writeln!(
                f,
                "\nExclusive access by cause                     Runs    Runtime"
            )?;
            for (cause, usage) in &self.exclusive_causes {
                writeln!(
                    f,
                    "  {:<42} {:>5} {:>10}",
                    cause.to_string(),
                    usage.runs,
                    duration(usage.run_ms)
                )?;
            }
        }
        if !self.wait_by_reason_ms.is_empty() {
            writeln!(f, "\nMeasured queue sleep by reason (completed jobs)")?;
            let mut reasons: Vec<_> = self.wait_by_reason_ms.iter().collect();
            reasons.sort_by_key(|(_, ms)| std::cmp::Reverse(**ms));
            for (label, ms) in reasons {
                writeln!(f, "  {label:<52} {:>10}", duration(*ms))?;
            }
        }
        if !self.blockers.is_empty() {
            writeln!(
                f,
                "\nLargest waits by final queue reason   Runs    Total wait"
            )?;
            let mut causes: Vec<_> = self.blockers.iter().collect();
            causes.sort_by_key(|(_, c)| std::cmp::Reverse(c.wait_ms));
            for (reason, counts) in causes.iter().take(5) {
                writeln!(
                    f,
                    "  {reason:<35} {:>5}  {:>12}",
                    counts.runs,
                    duration(counts.wait_ms)
                )?;
            }
        }
        Ok(())
    }
}

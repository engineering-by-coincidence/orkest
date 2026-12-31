# Is gate sharing helping?

Run `ork gate --stats` for a local report. Use `ork gate --stats --json` for the same comparisons
and a daily breakdown. Neither command enters the queue. Use `ork status` for work still running
or waiting.

## Reading the report

Start with **Total p95**, the time by which 95% of completed commands finished, including their wait.
Compare the last seven days with the preceding seven, then the last 30 days with the preceding 30.
The current window includes today so far. The Days column counts UTC dates with completed jobs. When a period
has few jobs or few active days, check the counts before drawing conclusions. A dash means no sample.

Look for three things together.

1. **Faster results.** Check Wait p50 (the median), Wait p95 (the slow end) and Total p95. A shorter
   queue helps only if execution time stays low enough for results to arrive sooner.
2. **Useful overlap.** Joined counts jobs that shared a turn. Overlap adds up the time
   these jobs and their hosts actually ran together. A check that ran for 20 seconds alongside a
   build for only 6 seconds contributes 6 seconds. Both commands must have recorded an end time.
   Several peers can overlap the same host, so the sum can exceed wall time.
   Their overlap appears on the day the check finished, even across midnight.
3. **Cost to other work.** Compare run times for primary jobs with and without a check. Compare
   failures per completed run and look for interrupted waits. If a few jobs dominate the queue,
   the final table shows where completed commands accumulated the most wait time.

These comparisons are observational. Machine load, cache warmth and the mix of tests change.
Sharing happens preferentially under light load. Overlap alone cannot tell how long the same work
would have taken in sequence. Check for the same pattern across several comparable weeks.

## What gets counted

Each top-level command that took a turn and reported its exit contributes one completion. A
nonzero exit or signal counts as a failure. Nested commands reuse their parent's turn. The
30-day table groups commands by how they entered.

- **Focused, shared** ran alongside a host. This includes verified package lint and type checks.
- **Focused, queued** encountered contention and eventually took the first slot.
- **Focused, no queue** took the first slot without encountering contention.
- **Primary, shared** counts builds and broad checks that joined an active job.
- **Same harness** counts the subset of all joined jobs admitted under their own harness’s scheduling.
- **Primary hosting** and **Primary alone** split main-slot builds and broad checks by overlap. A focused command in the first slot stays in its focused group.
- **Exclusive** includes explicit `--exclusive` jobs and commands whose independence is uncertain.

The Lost column counts abandoned queue entries discovered by a subsequent wait or completion. These are
reported on the day of discovery. An abandoned entry cannot tell why or exactly when the wait
ended. It contributes no estimated duration. If the gate process itself dies during execution, its
result may be missing.

## Why a job waited

`ork status` shows why a holder or waiter needs exclusive access. In JSON, `holder.exclusion`
distinguishes a benchmark, explicit request, shared resource setting, sensitive workload marker
or unverified command. An unverified script might be safe, but the gate cannot establish that
from its arguments and manifest. Check what it launches before changing its classification.
For a CPU or memory wait, `pressure_at_start` shows the first sample for that reason.

`exclusive_causes` counts completed exclusive runs and their runtime. `wait_by_reason_ms`
sums time spent sleeping between admission attempts, split when the reason changes. Several
waiters can accumulate time together. Sampling and setup are excluded. Older records without
these fields contribute to overall totals only. The separate `blockers` table groups each
job's entire wait by its final reason.

In JSON, `waited_behind` counts completed commands that yielded to
an earlier live ticket at least once, even when the final reason changed. Records collected
before this counter was introduced contribute no observations to it.

## Local data

The gate appends a record under `gate/trends/` in the ork home. Files are named by UTC day since
1970. Each completion stores its end time in milliseconds, queue and run durations, scheduling
category, whether it joined another job and one of its own harness, exclusive cause, queue reasons, sleep times and success. Interrupted waits store
only a count. No command text, arguments, working directories, session or process IDs, output or
hardware samples go into this history. No data is sent to a service.

`ork status --json` includes totals and the last result under `gate.recent`. They come from the last
40 records in `gate/timings.json` under the ork home, which hold durations in milliseconds,
completion time, policy, outcome and any admission sample, and no names, paths, arguments or output.
Before opening a log, the gate makes room within 40 files and 256 MiB of completed logs. It skips
live files and discards oversized logs before removing the oldest remaining output.

The report covers the latest 90 UTC dates. The first write for a new day prunes older daily files.
Collection starts with this version. Existing output logs and the 40-run diagnostic history stay
separate. A damaged line is skipped and reported. A failed measurement write never changes the
command's result.

In JSON, `periods` contains all five windows and `daily` contains dates with activity. Boundaries
are Unix seconds, with an exclusive end. Percentiles use nearest rank over individual completions,
including zero waits. The report computes turnaround on each command before calculating percentiles.

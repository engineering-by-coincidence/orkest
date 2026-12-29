# Quiet time and reboot handoffs

## Run a benchmark

The existing gate recognizes `cargo bench` and `vitest bench`, even with a filter.
For a timing test with a different name, request the same treatment explicitly.

```sh
ork gate -- cargo bench
ork gate --benchmark -- cargo test --release parser_latency
ork gate --urgent -- cargo bench
```

The gate allows the same test, build and check commands in all three cases. Put the
option on the outermost command. Use `--exclusive` alone for tests that only need a
shared service. Those can run on a busy host.

A benchmark has a 30-second budget to acquire both slots and see three consecutive
one-second readings with at most 20% CPU busy. Linux requires 4 GiB available after
cgroup limits. macOS requires normal memory pressure. If capacity cannot be verified,
the gate defers. A deferral prints **gate: deferred**, exits **75**, starts no child
and records no failed check. Retry later. A command that actually ran keeps its own
exit code, which can also be 75. Check the diagnostic before classifying the outcome.

`--urgent` reserves the next turn, asks hooked agents to yield and defers other
waiters. The reservation ends when the command exits or the request is cancelled.
It never interrupts a running job, overrides a reboot pause or skips the load check.
Jobs outside Orkest can still start during a run. Repeat unexpected measurements
before treating them as regressions.

## Pause this computer

In Herdr, choose **Orkest → This machine** (monitor icon) **→ Pause for reboot**. From a terminal outside an agent,
run `ork gate --pause`. Repeating the request preserves notes. The pause survives
a restart as long as the Orkest home is retained.

1. Orkest records each session's harness, ID, task, worktree and branch.
   It holds new gated work, delegations and automatic mail wakeups.
2. At their next supported hook, active agents get a request to save a resume point
   and end their turn. An agent runs, for example,
   `ork gate --checkpoint 'Parser updated. Run the focused tests and review the diff.'`
   Use one line of up to 2,048 bytes without secrets. Only the calling session can
   write its note. Idle sessions keep their existing details without being woken.
3. Read **Resume points** or run `ork gate --handoff`. With `--json`, `ready` means
   that all tracked active sessions checked in, no session or delegation is still
   working, and the gate is empty. A missing checkpoint stays visible even if the
   agent has closed. Check those sessions manually before rebooting. Orkest cannot
   see every tool, stop unhooked programs or verify unsaved editor buffers.
4. After reboot or to cancel, choose **Resume** or run `ork gate --resume`.
   Reopen the conversations you want. No agent is launched and no job is replayed.

## Pick up work elsewhere

From a trusted second machine with the source listed in its SSH host policy,
read the entire handoff before taking the source offline.

```sh
ork --on workstation gate --handoff --json
```

Only the report travels. Review it as private project data. Use your normal Git
workflow for the code and transfer any uncommitted files separately. Remote
pause, resume and checkpoint writes are unavailable. No credentials or transcripts
are collected. The latest file is `gate/handoff.json` under the Orkest home. When
another pause starts, the previous record stays in `gate/handoff-<start-ms>.json`.

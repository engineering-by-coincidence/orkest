# Worker activity

`ork run follow <id> --view` shows what the worker of a run does, on three pages. In Herdr the
terminal of each worker opens with it. The pages are made from the files of the run without asking a
model:

| Key | Page | What it shows |
| --- | --- | --- |
| `1` | Overview | How the run stands, what the worker said last and when, what blocks it, milestones, checks and the next step. |
| `2` | Activity | Messages, failures, steps in the gate and uses of tools in order. Repeated looks at the same thing share a line with their count and time. |
| `3` | Raw output | The log of the run, as `ork run follow <id>` prints it. |

Tab goes to the next page. Arrows, `j` and `k`, the page keys, `g` and `G` move within one, and `q`
closes the view while the run goes on.

The overview keeps apart what is established and what a worker says about itself:

| Mark | Means |
| --- | --- |
| `✓` passed, `✗` failed | The gate ran this command and saw how it ended. A failure stays until the same command passes. |
| `•` reported, `→` next | The worker says so. |
| `⚠` | The worker says that it is blocked. Work that it calls done clears this, and so does a check that had failed and passes now. |
| `!` | A tool failed, and the worker has said and done nothing since. |

Only commands run through `ork gate` count as checks. While one waits, the page says what runs
first and that the result is not verified yet. Workers are asked to say when they reach a milestone,
change direction or are blocked, with `Done:`, `Blocked:` and `Next:` in front where that fits.
Under what a worker said last stands what it has thought since. One that does neither is shown with
its last action. After five minutes without any sign of a working one, the page says for how long and
what it did last.

The run and the gate write these events to `events.jsonl` beside the log of the run, checks without
their arguments, and nothing leaves the machine. A sandbox that keeps commands from writing to
`~/.cache/ork` hides the checks in it from this page. In a pipe, with `--json`, with `--on` and with
`TERM=dumb` the flag changes nothing. `NO_COLOR` takes the colours away.

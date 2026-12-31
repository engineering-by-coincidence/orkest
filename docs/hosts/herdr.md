# Herdr

What `ork` relies on in `herdr-core` (`hc`), the terminal runtime of Herdr, from its schema and
behaviour in version 0.1.23 on 2026-12-23. Test again before relying on something not listed.

## What the core offers

Every process started inside a terminal of Herdr inherits two environment variables:

| Variable             | Holds                                               |
| -------------------- | --------------------------------------------------- |
| `HC_TERMINAL_ID`     | The terminal's address on this core, such as `t7`.  |
| `HC_TERMINAL_SOCKET` | Path to the Unix domain socket of `herdr-core`.     |

Without both variables, `ork` does nothing for Herdr and pays nothing for it.

The socket speaks JSON-RPC 2.0 with parameters by name, one JSON object per line, without a `hello`
handshake. `ork` gives each interaction at most 300 ms in total, connecting included. A hook that
has less time left gives it only that. Every connection, timeout or protocol error is ignored, so a
missing or wedged core never slows down or fails a hook or a run.

`ork` uses four methods:

| Method           | Parameters                                                        | Returns / effect                                                                 |
| ---------------- | ----------------------------------------------------------------- | -------------------------------------------------------------------------------- |
| `terminal.get`   | `terminal`                                                        | One `Terminal`: `address`, `pid`, `cwd`, `state`, `labels` and `status.app`.     |
| `terminal.list`  | `{}`                                                              | Live terminals on this core (`t7`), then connected cores (`machine/t7`).         |
| `terminal.label` | `terminal`, `labels`                                              | Sets `key: value` pairs; an empty value (`""`) removes a label.                  |
| `terminal.run`   | `parent`, `rm: true`, `no_notify: true`, `cwd`, `env`, `argv`, `labels` | Starts a child terminal below `parent` that removes itself as soon as it exits.  |

`pid` on a `Terminal` is the process id of its root program, which is also the POSIX session leader
(`getsid`) of processes running inside that terminal. Herdr carries terminal labels from connected
machines to the desktop application, so labels must stand on their own without local file lookups.

## Session labels

`ork` manages nine labels on the terminal of an interactive session:

| Label         | Holds                                                                                      |
| ------------- | ------------------------------------------------------------------------------------------ |
| `ork.session` | The session identifier as the harness reports it.                                          |
| `ork.name`    | The name `ork` gave the session, such as `strorbel-website-04`.                            |
| `ork.harness` | `claude-code`, `codex` or `antigravity`.                                                   |
| `ork.model`   | The model identifier, when known.                                                          |
| `ork.effort`  | The reasoning effort, when known and not the unnamed default.                              |
| `ork.state`   | `working`, `idle`, `interrupted` or `asking`.                                              |
| `ork.agents`  | Count of running sub-agents (`1`, `2`, …); omitted when none run.                          |
| `ork.focus`   | The session's one-line caption from `ork focus`, when set.                                 |
| `ork.quota`   | One line of JSON with what is left on the session's account for its model (see below).     |

A value that is unknown is removed by sending `""`. `ork` compares the desired map against the
labels the terminal already carries and sends only the keys that differ, omitting `terminal.label`
altogether when nothing changed. Non-`ork` labels on the terminal are untouched. `ork` puts no account,
path or balance on a label itself; `ork.focus` is what an agent says with `ork focus` or the first
line of a task.

### Effort in a pane

Both skins show one through seven filled bars for minimal, low, medium, high, xhigh, max and
ultra. An open circle means none and two linked circles mean persistent. Compact panes put
the name in the tooltip. An explicit effort wins over a model suffix. An unfamiliar value
keeps its name without a guessed level. The launch menu lists options across models in each
harness. Check `ork models <harness>` for the levels a particular model offers.

A new level goes on the label with the next event that knows it. When Herdr does not answer in
time, the event after that writes the labels again. No harness sends a dependable event when its
user changes the level between two turns. Claude Code (`/effort` and the model picker), Codex and
Kiro write it to a file at once. `ork status --json` reads that and names the level in
`chosen_effort` until an event brings it to the label. The plugin shows it when it next asks, at
most 30 seconds later. The keyboard shortcut of Claude Code, Antigravity, OpenCode and sessions on
another machine show it only with the next turn.

### Restoring an interrupted session

On an explicit Claude Code resume within ten minutes of closing, `ork` fills in a missing
model or effort from the last report for that conversation and account. The private
`sessions/*.resume` file records the session ID, account and home, timestamp, model and effort.
After a kill without a closing event the ten minutes start at the last state change. A new
model discards the old effort. A fresh start, a different home or an account identified by a
credential variable gets no saved settings. Reopening consumes the file and session pruning
removes expired files. These values affect what `ork` reports, never the launch arguments.

When a restored shell is still waiting for Codex or Claude Code, the pane checks for a direct
child resuming the exact session on that machine. Only the match result returns to Herdr.
**Show** needs a single matching live agent. **Resume** checks the shell again before starting
a child and verifies the child's parent, machine, harness and session before showing it.

### `ork.quota`

`ork.quota` comes from the cached reading in `quota/readings.json`; no hook ever waits for a vendor
CLI. It cuts the account's reading down to the pools that count for the session's model — every
unnamed pool, plus every pool of whose name at least one word appears in the model identifier
regardless of case (`Fable` for `claude-fable-5`, `Gemini Models` for `gemini-4-…`) — ordered from
the shortest window to the longest, with the field names and units of `ork quota --json`:

```json
{"read":1798051628,"windows":[{"name":"5h","minutes":300,"left":15.0,"resets":1798060000},{"pool":"Fable","name":"weekly","minutes":10080,"left":37.0,"resets":1798200000}]}
```

Windows of an unnamed pool omit `"pool"`, and credit balances and spending totals are omitted. When
no reading is on file or no window counts for the model, `ork.quota` is absent (and any earlier one
is removed).

While a session in Herdr is working and its account's reading is missing or at least ten minutes
old, a hook starts at most one detached background process (`setsid`, no standard input or output,
not waited on). It asks that single account, merges the answer into `quota/readings.json`, and
renews the session's `ork.quota` label. Sessions outside Herdr and delegated workers never start it.

When a remote pane has a missing or stale label, its header asks the terminal's own machine
through Herdr Core for `ork quota --label --harness <harness> --session <id>`. This internal
request returns only the cached windows above for the exact open session, or `null`. It never
requests a vendor refresh. It retries once a minute while visible and stops when the label is
fresh. A reading older than an hour is discarded. After restoring a shell the session may need
its first prompt to register its account again. A local account cannot fill that gap.

## Worker labels

When `ork run` or `ork consult` starts a worker from a terminal of Herdr, it opens a child terminal
running `<ork> run follow <id> --view` with `rm: true` and `no_notify: true` (`notify: false` on the
created terminal) and these labels:

| Label         | Holds                                                          |
| ------------- | -------------------------------------------------------------- |
| `ork.run`     | The run number (`1`, `2`, …).                                  |
| `ork.harness` | `claude-code`, `codex`, `antigravity`, `opencode` or `kiro`.   |
| `ork.model`   | The model identifier.                                          |
| `ork.effort`  | The effort, when one was requested.                            |
| `ork.state`   | `working`.                                                     |
| `ork.focus`   | The first non-empty line of the task, cut to 100 characters.   |

The child terminal closes and disappears when `ork run follow` exits at the end of the run. Workers
themselves (`ORK_RUN` set) take no part in session labeling.

## Reading worker activity

The terminal of a worker runs `ork run follow <id> --view`, which works in any other terminal as well.
It has three pages, made from the files of the run without asking a model:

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
its last action.

The run and the gate write these events to `events.jsonl` beside the log of the run, checks without
their arguments, and nothing leaves the machine. A sandbox that keeps commands from writing to
`~/.cache/ork` hides the checks in it from this page. In a pipe, with `--json`, with `--on` and with
`TERM=dumb` the flag changes nothing. `NO_COLOR` takes the colours away.

## Which terminal gets them

Session labels are synced whenever a hook changes the session on file, at every prompt, after a
`/clear` handover, in `ork focus` and the MCP `focus` tool, and after a background quota refresh.
When a session ends — or is later found gone after ending without `SessionEnd`, attempted at most
once per gone session when `ork` runs in a terminal of Herdr and sharing one 300 ms interaction —
its nine labels are removed from any terminal carrying its `ork.session`.

The target terminal for a session is chosen in order:

1. **The terminal in `HC_TERMINAL_ID`,** when it is live and its `pid` equals `getsid` of the
   process that called `ork`.
2. **The live terminal that already carries `ork.session` with this session's id** (or the id it
   just replaced across `/clear`). This covers Codex's shared `app-server` — which detaches into
   its own POSIX session while keeping the environment of the first window that started it — as
   well as the detached quota refresh process.
3. **For Codex only, the single free Codex terminal in the session's directory:** a live local
   terminal (no `/` in `address`) whose `status.app` is `codex`, whose `cwd` resolves to the
   session's directory, and whose `ork.session` is unset or names a session that is no longer open.
   If zero or several terminals match, none is labeled.

Two further rules protect shared and moved terminals:

- **A session inside another session's turn** (such as `claude -p` run by an outer agent without
  `ork run`) shares the outer terminal. While the chosen terminal carries `ork.session` of another
  open session that is working, `ork` leaves the terminal alone.
- **A session resumed in another terminal** has its `ork.*` labels removed from any former live
  terminal that still carried its `ork.session`.

For a worker terminal started by `ork run` or `ork consult`, `parent` is the live terminal carrying
`ork.session` of the calling session when there is one, and otherwise `HC_TERMINAL_ID`.

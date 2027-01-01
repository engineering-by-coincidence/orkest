# Scope

`ork` lets coding agents from different vendors work on one codebase without getting in each
other's way. It does the eight things below and nothing else. Read this before adding a command, a
store or a harness.

## What ork does

1. **Presence.** Every agent session on the machine is known by name, with its harness, account,
   model and effort, project and worktree, the sub-agents that it runs, whether it is working, idle,
   asking its user or gone, and a one-line caption of what it is doing. A session registers through
   its harness's hooks, however it was started. Its name identifies it for mail and Herdr, leaving
   conversation titles for topics. After `/clear` it keeps its name and unread mail where the harness
   reports the clear. A session that starts in a worktree where another is open is told so.
2. **Mail.** A session sends a message to another session, or to every session in a project,
   whatever harness or account either runs under. The user can send one too, from a host
   application. An idle recipient is woken through its harness's own queue, without the user
   relaying anything. Where that is not possible the message waits for the recipient's next turn,
   and the sender is told which of the two happened. It also hears when a recipient ends without
   having read its message.
3. **The gate.** Builds, test suites and project-wide checks share a machine-wide queue.
   Independent jobs from one harness can run together. `--exclusive` reserves the gate for one
   command. Benchmarks also wait for a quiet host. An urgent benchmark asks agents to yield and takes
   the next free turn.
   A reboot pause holds new work and keeps a private handoff under `gate/` with session
   locations, focus and confirmed next steps. See [quiet time](quiet.md). The gate reports waiters
   and retains 40 detailed timings and 90 days of local trends without arguments or paths. A hook
   refuses a heavy command started outside the gate. It knows whole runs of the tools that the
   [README](../README.md) names. Cargo's check and clippy are light on purpose.
   The gate takes nothing but tests, builds and checks, which it knows by name. A
   user who lets agents use it without being asked allows what a project's own tests can do.
4. **Delegation.** A session hands a bounded task, or a question, to another vendor's CLI and gets
   the result back, with a record of what ran. A question can be looked up on the web if the caller
   says so; Antigravity cannot switch its search off, and `ork` says so. A start is refused when the
   allowance is used up, except with OpenCode, which pays from a balance; a run is stopped once
   Codex's log shows that it has begun to spend bought credits (the only one that goes on with them
   by itself; the watch cannot prevent the first request), unless the user allows that. A task is
   also refused while another one runs in the same worktree. In Herdr a task can go to an ordinary session
   in a pane, which the user watches and can type into. The one that asked gets the answer of each turn,
   sends more as mail and hears of questions. Only the user, in `policy.json`, can turn questions off.
5. **Quota.** What is left of the allowance of each account, when that resets, whether it will last
   until then or expire unused, and what is left of a balance or was spent. This covers the accounts
   of Claude Code, Codex, Antigravity, Kiro and OpenRouter (`ork status` says which one a session
   uses). The numbers come from the vendors' own CLIs and services without a prompt to a model, and
   each says how old it is. They are renewed when someone looks, and in Herdr also while agents
   work, so no program has to stay running for them.
6. **[Worktrees](worktrees.md).** Agents add them in one folder, and a hook refuses any other place.
   Once a day `ork` removes those in it that are finished and unused, and it says what keeps the
   others. An agent that starts in one finds there what Git ignores but the project needs.
7. **Wiring.** Setup installs, checks or removes hooks and MCP servers. It respects the
   [OpenCode opt-out](harnesses/opencode.md). With `lsof` and `ps`, `ork setup --check` can flag
   servers still using a replaced executable. Reconnect those servers when their sessions are idle.
8. **Other machines over SSH.** `ork --on <host> …` runs `status`, `quota`, `models`, `consult`,
   `run`, `gate --handoff` and `mail send` through the user's own `ssh` setup. Mail
   to `<name>@<host>` reaches a session there, and an answer comes back the same way. Only hosts that
   the user has named in `policy.json` can be reached: without that, an agent that may run `ork` could
   get around a rule that keeps it from `ssh`. Nobody can answer a question of `ssh`, so a connection
   that asks one fails. The rules of the machine where an agent works apply: its accounts, its
   policy, its gate. A worker sees the checkout there, so what it needs has to be pushed first. That
   is at the same place below the home, or where `policy.json` says that a folder is on that host.

## Commands

| Command            | Job                                                                              |
| ------------------ | -------------------------------------------------------------------------------- |
| `ork setup`        | Install, check or remove the hooks and the MCP server in each harness.           |
| `ork hook`         | The one entry point harness hooks call. Not for people.                          |
| `ork mcp`          | Serve presence and mail to a harness as MCP tools. Not for people.               |
| `ork status`       | Sessions, gate holders and queue, and running delegations. JSON includes timings. |
| `ork focus`        | Set this session's one-line caption.                                             |
| `ork mail`         | Send, read, wait for and acknowledge mail.                                       |
| `ork gate`         | Queue checks or benchmarks, pause for reboot, collect handoffs or see `--stats`. |
| `ork run`          | Run a task on another harness and model, unseen or in a pane; follow or steer it. |
| `ork consult`      | Ask another model for a review or an investigation, in its CLI's no-write mode.  |
| `ork models`       | List the exact model identifiers each installed CLI offers.                      |
| `ork quota`        | What is left of each account's allowance, balance and spending, as text or JSON. |
| `ork worktree`     | List the other worktrees of a repository, and why each one is still there.       |
| `ork paths`        | Show where `ork` keeps its state.                                                |

That is all thirteen the gate allows. `--help` after any command lists its options, `--json` prints a
report as JSON, `--on <host>` runs `status`, `quota`, `models`, `consult`, `run` and `mail send` on
another machine over `ssh`, and a `-` at the end of a text reads the rest from standard input. The
MCP tools mirror `status`, `focus` and `mail` on this machine; they offer nothing a command lacks.

## Rules that keep it small

- **State is derived, not reported.** Working and idle come from hook events. Gone comes from the
  last of them, and from the operating system when a session was killed or its harness has no such
  event: the process has ended, or the lock that a harness holds on an open session is free. Who
  shares a worktree comes from presence. Agents report none of it. "Asking its user" is shown where
  a harness has an event for it; a question asked in plain text looks the same as idle.
- **A failing hook never stops an agent.** If `ork hook` breaks, the harness carries on as if it had
  not been called. Refusing a heavy command is an answer, not a failure. Running out of time is the
  exception: Claude Code has refused a command then, so the hook has a minute where it needs
  milliseconds.
- **A coordinator is a session, not a subsystem.** It reads `ork status`, hands over tasks and sends
  mail like any other session. A session that was handed a task in a pane cannot open more of them.
- **Stores prune themselves.** Each store drops what has expired when it writes. There is no
  cleanup command. Operator handoffs remain until the user retires them.
- **Each machine keeps its own state.** With `--on`, one asks the other and shows the answer. Nothing
  is synchronised, and `ork` has no service, port or key of its own for it.
- **Policy is a file.** Which harnesses, models and accounts a repository allows, whether one may
  spend credits, and which hosts may be reached over `ssh`, is configuration that `ork` reads. It
  has no command of its own.
- **Quota is a reading.** `ork` picks no model, account or harness by it.
- **Agents learn from `ork` what it is for.** Its hooks and tools tell them at the first prompt —
  and after compaction, except in Antigravity and Kiro, where no hook reaches the agent then —
  delegation and quota included, so nobody has to describe its commands in an instruction file.

## Host applications

`ork` draws one thing itself: the pages of `ork run follow --view`, about one run. A host application
shows the rest from what `ork` reports as JSON, and passes on what its user clicks. The code for that
is under `adapters/`. Each part has a script that installs and removes it and leaves the user's
settings alone; the one for Herdr also keeps files that the user has changed.

- **Herdr** is where people use `ork` most. Its desktop plugin, plain or with the Winamp skin, has:
  - Coordination for pending decisions, shared worktrees, gate activity and reboot pauses, plus
    access to sessions with their sub-agents, what they do and who needs the user, here and on
    others that Herdr is connected to;
  - a message to an agent, typed into its terminal when it is idle and sent as mail when it is not;
  - a new agent, launchers for new tabs, and a button that resumes a conversation in its pane. For
    these the plugin starts the harness through Herdr, without `ork`. Codex gets `--no-daemon`
    there, because its hooks do not know their terminal otherwise;
  - the quota of the agent in front and of all accounts, with balances and spending.
- **Labels.** A hook that runs in a terminal of Herdr puts on it what the plugin shows there: name,
  session, harness, model, effort, state, sub-agent count, caption and quota. A newer reading of an
  account goes on all its sessions as soon as one of them works. Herdr carries labels from one
  machine to another. `ork` puts no account, path or balance on a label itself; a caption
  is what an agent says or the first line of a task.
- **Workers.** What `ork run` and `ork consult` start from a terminal of Herdr gets a terminal of
  its own below that of the caller. It opens with what the worker reached, what stops it and what the
  gate confirmed, from local records without a model. The raw output is one key away.
- **The menu bar app for macOS and the widget for Plasma** draw `ork quota --json`. Both are
  optional: `ork setup` does not install them, and nothing depends on them.

## Harnesses

`ork` supports Claude Code, Codex, Antigravity, OpenCode and Kiro, and gives each of them
everything: presence, mail that wakes an idle session, the gate, `ork run` and `ork consult` —
OpenCode and Kiro without an MCP server, because OpenCode has no sandbox that stops the commands, and
in Kiro a call of a tool names no session. What a CLI cannot do, its page under `docs/` says.
OpenCode runs only models with open weights, because Claude, GPT and Gemini have a CLI of their own.
A further harness is added when someone uses it.

A harness's contract is a page under `docs/`, written before its code. It states, from a test
against the real CLI:

- which hook events it sends, and which it skips when a session is interrupted or killed;
- how an idle session is woken. The first four each take a message from another process into the
  session's own queue — Claude Code and OpenCode through a local socket, Codex through its app
  server, Antigravity through a local server that it runs — while Kiro wakes when a background
  `ork mail wait` job of its agent ends. None of them needs a terminal multiplexer;
- what a command in its sandbox can read, write and lock, because agents call `ork` from there;
- how its no-write mode is switched on, with an attempted write that was refused. `ork consult`
  does not offer a CLI until this is shown;
- which account a child process runs under. `ork run` and `ork consult` say which one they used
  and never switch it on their own.

## Sharing the gate

The first live ticket gets the next turn unless an urgent benchmark takes priority. Every additional
job needs the spare CPU and memory named below. Within one harness, each slot beyond two also needs
four processors and 4 GiB per job across the group. Earlier tickets stop new peers. All jobs finish
before a new main turn. Read-only callers cannot reserve a place. Explicit exclusivity, benchmarks,
unknown or sensitive commands and shared resources still take precedence. Use `--exclusive` for
fixed ports or timing-sensitive work.

Across harnesses or with uncertain identity, one independent job can join under load limits. The
oldest compatible focused check may pass a waiting build. Filtered Cargo tests, pytest cases, up to
five Vitest files and verified npm or pnpm lint and typecheck scripts count as focused. They need
four logical processors, two idle equivalents, 20% idle and 4 GiB available. A second broad job
(including a single local Node .test.js, .test.mjs or .test.cjs file) needs 12 processors, eight idle
equivalents, 50% idle and 12 GiB. Linux samples 150 ms and checks cgroup limits. macOS samples one
second, needs normal memory pressure and counts free pages and pageable file cache less the kernel
reserve. A sandbox that forbids `top` there leaves no sample, so a job started inside one waits for
its own turn. Uncertain readings keep the check waiting. Shared directories and resource overrides
prevent overlap.

`ork status` shows active commands, each waiter's age and why it queued.
[`ork gate --stats`](gate-stats.md) compares queue and run times, failures and actual overlap, from
measurements that stay on this machine.

## What ork does not do

- **Orchestrate swarms.** No rooms, halls, hordes, teams, presets, leads or sub-swarms.
- **Run autonomous loops.** No foundry, smelter, step runner or side missions.
- **Draw a terminal interface beyond the pages of one run, or arrange panes.** `ork` starts a
  terminal in Herdr and names its tab. Herdr places it there, and the user moves it.
- **Launch sessions without a task, wrap them, or choose accounts for them.** One that gets a task in
  a pane has the account of its caller. The user starts any other; the hooks register it.
- **Move a session to another account when its allowance is used up.** The user decides that.
- **Keep a work board.** Work is tracked as issues on the forge.
- **Synchronise between machines.**
- **Benchmark, rank or recommend models.** Quota says how much is left, not how good a model is; the
  menu bar app only points at allowance that would expire unused.
- **Update itself.** `cargo xtask install` replaces the binary and rewires the hooks.

Moving something between this list and the first one is a change to this file, in a pull request
of its own that says what use justifies it.

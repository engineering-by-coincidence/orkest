# Scope

`ork` lets coding agents from different vendors work on one machine and one codebase without
getting in each other's way. It does the seven things below and nothing else. Read this before
adding a command, a store or a harness.

## What ork does

1. **Presence.** Every agent session on the machine is known by name, with its harness, account,
   model and effort, project and worktree, the sub-agents that it runs, whether it is working, idle,
   asking its user or gone, and a one-line caption of what it is doing. A session registers through
   its harness's hooks, however it was started, and has the same name in the harness itself where a
   hook can set that. After `/clear` it keeps its name and its unread mail, where the harness says
   that it was cleared. A session that starts in a worktree where another is open, working or idle,
   is told so.
2. **Mail.** A session sends a message to another session, or to every session in a project,
   whatever harness or account either runs under. The user can send one too, from a host
   application. An idle recipient is woken through its harness's own queue, without the user
   relaying anything. Where that is not possible the message waits for the recipient's next turn,
   and the sender is told which of the two happened. It also hears when a recipient ends without
   having read its message.
3. **The gate.** Heavy commands, such as full test suites, builds and project-wide checks, run one
   at a time across the machine. A hook refuses a heavy command started outside the gate. It knows
   whole runs of the tools that the [README](../README.md) names, and Cargo's check and clippy are
   light on purpose. The gate takes nothing but tests, builds and checks, which it knows by name. A
   user who lets agents use it without being asked allows what a project's own tests can do.
4. **Delegation.** A session hands a bounded task, or a question, to another vendor's CLI and gets
   the result back, with a record of what ran. A question can be looked up on the web if the caller
   says so; Antigravity cannot switch its search off, and `ork` says so. A start is refused when the
   allowance is used up, except with OpenCode, which pays from a balance; a run is stopped once
   Codex's log shows that it has begun to spend bought credits (the only one that goes on with them
   by itself; the watch cannot prevent the first request), unless the user allows that. A task is
   also refused while another one runs in the same worktree.
5. **Quota.** What is left of the allowance of each account, when that resets, whether it will last
   until then or expire unused, and what is left of a balance or was spent. This covers the accounts
   of Claude Code, Codex, Antigravity, Kiro and OpenRouter (`ork status` says which one a session
   uses). The numbers come from the vendors' own CLIs and services without a prompt to a model, and
   each says how old it is. They are renewed when someone looks, and in Herdr also while agents
   work, so no program has to stay running for them.
6. **Files for a worktree.** An agent that starts in a linked worktree finds there what Git ignores
   but the project needs: the `.env` files of the main checkout, and what its `.worktreeinclude`
   names. Nothing is overwritten, and the agent is told what was copied.
7. **Wiring.** One command installs the hooks and the MCP server into each harness it finds, checks
   them, and removes them again.

## Commands

| Command            | Job                                                                              |
| ------------------ | -------------------------------------------------------------------------------- |
| `ork setup`        | Install, check or remove the hooks and the MCP server in each harness.           |
| `ork hook`         | The one entry point harness hooks call. Not for people.                          |
| `ork mcp`          | Serve presence and mail to a harness as MCP tools. Not for people.               |
| `ork status`       | Sessions, who is inside the gate, and running delegations, as text or JSON.      |
| `ork focus`        | Set this session's one-line caption.                                             |
| `ork mail`         | Send, read, wait for and acknowledge mail.                                       |
| `ork gate`         | Run `ork gate -- <command>` when the gate is free.                               |
| `ork run`          | Run a bounded task on another harness and model; follow it or steer it.          |
| `ork consult`      | Ask another model for a review or an investigation, in its CLI's no-write mode.  |
| `ork models`       | List the exact model identifiers each installed CLI offers.                      |
| `ork quota`        | What is left of each account's allowance, balance and spending, as text or JSON. |
| `ork paths`        | Show where `ork` keeps its state.                                                |

That is all twelve the gate allows. `--help` after any command lists its options, `--json` prints a
report as JSON, and a `-` at the end of a text reads the rest from standard input. The MCP tools
mirror `status`, `focus` and `mail`; they offer nothing a command lacks.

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
- **A coordinator is a session, not a subsystem.** It reads `ork status` and sends mail like any
  other session.
- **Stores prune themselves.** Each store drops what has expired when it writes. There is no
  cleanup command.
- **One machine.** Nothing is synchronised between hosts.
- **Policy is a file.** Which harnesses, models and accounts a repository allows, and whether one
  may spend credits, is configuration that `ork run` and `ork consult` read. It has no command of
  its own.
- **Quota is a reading.** `ork` picks no model, account or harness by it.
- **Agents learn from `ork` what it is for.** Its hooks and tools tell them at the first prompt —
  and after compaction, except in Antigravity, which has no such event — delegation and quota
  included, so nobody has to describe its commands in an instruction file.

## Host applications

`ork` draws nothing itself. A host application shows what `ork` reports as JSON, and passes on what
its user clicks. The code for that is under `adapters/`. Each part has a script that installs and
removes it and leaves the user's settings alone; the one for Herdr also keeps files that the user
has changed.

- **Herdr** is where people use `ork` most. Its desktop plugin, plain or with the Winamp skin, has:
  - all sessions with their sub-agents, what they do and who needs the user, on this machine and on
    others that Herdr is connected to;
  - a message to an agent, typed into its terminal when it is idle and sent as mail when it is not;
  - a new agent, launchers for new tabs, and a button that resumes a conversation in its pane. For
    these the plugin starts the harness through Herdr, without `ork`. Codex gets `--no-daemon`
    there, because its hooks do not know their terminal otherwise;
  - the quota of the agent in front and of all accounts, with balances and spending.
- **Labels.** A hook that runs in a terminal of Herdr puts on it what the plugin shows there: name,
  session, harness, model, effort, state, sub-agent count, caption and quota. Herdr carries labels
  from one machine to another. `ork` puts no account, path or balance on a label itself; a caption
  is what an agent says or the first line of a task.
- **Workers.** What `ork run` and `ork consult` start from a terminal of Herdr gets a terminal of
  its own below that of the caller, where one can watch the model think and work.
- **The menu bar app for macOS and the widget for Plasma** draw `ork quota --json`. Both are
  optional: `ork setup` does not install them, and nothing depends on them.

## Harnesses

`ork` supports Claude Code, Codex, Antigravity, OpenCode and Kiro, and gives each of them
everything: presence, mail that wakes an idle session, the gate, `ork run` and `ork consult`.
OpenCode and Kiro have only the last two so far; the rest comes next. What a CLI cannot do, its page
under `docs/` says. OpenCode runs only models with open weights, because Claude, GPT and Gemini have
a CLI of their own. A further harness is added when someone uses it.

A harness's contract is a page under `docs/`, written before its code. It states, from a test
against the real CLI:

- which hook events it sends, and which it skips when a session is interrupted or killed;
- how an idle session is woken. The first three each take a message from another process into the
  session's own queue: Claude Code through a local socket, Codex through its app server, Antigravity
  through a local server that it runs. None of them needs a terminal multiplexer;
- what a command in its sandbox can read, write and lock, because agents call `ork` from there;
- how its no-write mode is switched on, with an attempted write that was refused. `ork consult`
  does not offer a CLI until this is shown;
- which account a child process runs under. `ork run` and `ork consult` say which one they used
  and never switch it on their own.

## Replacing the previous tool

The previous tool is also called `ork`. `cargo xtask install` replaces it on a machine in one go,
because two gates cannot see each other's queue and two mailboxes split the mail.

- **Everything of it goes:** its command, hooks and servers in every harness, status lines, skills,
  slash commands, login items, shell functions, desktop display and Herdr plugin. What the shell
  functions added for the user, such as a permission mode, stays as plain aliases.
- **It can be undone.** Whatever is moved or changed is copied to `~/.local/state/ork-install/`
  first, and the command ends with the lines that bring it back.
- **Nothing is imported.** The two keep their state in different directories. The previous tool's data
  stays where it is, to be deleted by hand.
- **Files that people write are only named,** such as instruction files that mention old commands.

Some things have another name now:

| Before                                            | Now                                            |
| ------------------------------------------------- | ---------------------------------------------- |
| `peers`, `ork chief status`                       | `ork status`                                   |
| `peer-mailbox`, `ork chief send`                  | `ork mail`                                     |
| `ork progress` with its goal, task and stage      | `ork focus`; the state is derived              |
| `ork chief spawn`, `ork claude`, `ork codex`, ... | the harness itself, or the plugin              |
| `run_agent.py`, its jobs and events               | `ork run`                                      |
| `run_agent.py consult`, `--diff`, `--attach`      | `ork consult ... -` (`-` reads standard input) |
| `monitor`, `get_usage`                            | `ork quota`                                    |
| `ork policy`                                      | `~/.config/ork/policy.json`                    |
| `gpt:sol`, routes, families                       | an exact name from `ork models`                |
| `ork gate --heavy`, `--label`                     | `ork gate -- <command>`                        |
| `ork update`                                      | `git pull && cargo xtask install`              |

Once the last machine has switched, `crates/xtask/src/previous` and this section are deleted
together.

## Later

Wanted, but not started. The pull request that builds a part moves it up to the lists above.

- **Other machines over SSH.** `ork --on <host> …` runs the same command with the `ork` of another
  machine, through the user's own `ssh` setup: `status`, `quota`, `models`, `consult`, `run` with
  `follow` and `steer`, and `mail send`. A reply goes back the same way.
  - One machine asks the other and shows the answer. Nothing is synchronised, and `ork` gets no
    service, port or key of its own for it.
  - The rules of the machine where the agent works apply: its accounts, its policy, its gate.
  - Only hosts that the user has named in `policy.json` can be reached. Without that, an agent that
    may run `ork` could get around a rule that keeps it from `ssh`.
  - Nobody can answer `ssh` there, so a connection that asks for something fails and says what for.
  - A worker sees the checkout on its own machine. What it needs has to be pushed first.

## What ork does not do

- **Orchestrate swarms.** No rooms, halls, hordes, teams, presets, leads or sub-swarms.
- **Run autonomous loops.** No foundry, smelter, step runner or side missions.
- **Draw a terminal interface or drive a terminal multiplexer.** The labels and terminals in Herdr
  are for its plugin.
- **Launch or wrap interactive sessions, or choose accounts for them.** The user starts a session,
  also from a host application; the hooks register it.
- **Move a session to another account when its allowance is used up.** The user decides that.
- **Keep a work board.** Work is tracked as issues on the forge.
- **Synchronise between machines.**
- **Benchmark, rank or recommend models.** Quota says how much is left, not how good a model is; the
  menu bar app only points at allowance that would expire unused.
- **Update itself.** `cargo xtask install` replaces the binary and rewires the hooks.

Moving something between this list and the first one is a change to this file, in a pull request
of its own that says what use justifies it.

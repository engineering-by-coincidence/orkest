# Scope

`ork` lets coding agents from different vendors work on one machine and one codebase without
getting in each other's way. It does the five things below and nothing else. Read this before
adding a command, a store or a harness.

## What ork does

1. **Presence.** Every agent session on the machine is known by name, with its harness, account,
   project and worktree, whether it is working, idle, asking its user or gone, and a one-line
   caption of what it is doing. A session registers through its harness's hooks, however it was
   started. A session that starts in a worktree where another is already working is told so.
2. **Mail.** A session sends a message to another session, or to every session in a project,
   whatever harness or account either runs under. An idle recipient is woken through its harness's
   own queue, without the user relaying anything. Where that is not possible the message waits for
   the recipient's next turn, and the sender is told which of the two happened.
3. **The gate.** Heavy commands, such as full test suites, builds and project-wide checks, run one
   at a time across the machine. A hook refuses a heavy command started outside the gate. It knows
   whole runs of the tools that the [README](../README.md) names, and Cargo's check and clippy are
   light on purpose. The gate takes nothing but tests, builds and checks, which it knows by name. A
   user who lets agents use it without being asked allows what a project's own tests can do.
4. **Delegation.** A session hands a bounded task, or a question, to another vendor's CLI and gets
   the result back, with a record of what ran.
5. **Wiring.** One command installs the hooks and the MCP server into each harness it finds, checks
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
| `ork gate`         | Run a heavy command when the gate is free.                                       |
| `ork run`          | Run a bounded task on another harness and model; follow it or steer it.          |
| `ork consult`      | Ask another model for a review or an investigation, in its CLI's no-write mode.  |
| `ork models`       | List the exact model identifiers each installed CLI offers.                      |
| `ork paths`        | Show where `ork` keeps its state.                                                |

That is eleven of the twelve the gate allows. The MCP tools mirror `status`, `focus` and `mail`;
they offer nothing a command lacks.

## Rules that keep it small

- **State is derived, not reported.** Working and idle come from hook events. Gone comes from the
  last of them, and from the operating system when a session was killed or its harness has no such
  event: the process has ended, or the lock that a harness holds on an open session is free. Who
  shares a worktree comes from presence. Agents report none of it. "Asking its user" is shown where a
  harness has an event for it; a question asked in plain text looks the same as idle.
- **A failing hook never stops an agent.** If `ork hook` breaks, the harness carries on as if it had
  not been called. Refusing a heavy command is an answer, not a failure. Running out of time is the
  exception: Claude Code has refused a command then, so the hook has a minute where it needs
  milliseconds.
- **A coordinator is a session, not a subsystem.** It reads `ork status` and sends mail like any
  other session.
- **Stores prune themselves.** Each store drops what has expired when it writes. There is no
  cleanup command.
- **One machine.** Nothing is synchronised between hosts.
- **Policy is a file.** Which harnesses, models and accounts a repository allows is configuration
  that `ork run` and `ork consult` read. It has no command of its own.
- **No terminal interface.** A host application draws what `ork status --json` reports, through a
  file under `adapters/`.

## Harnesses

The gate, presence and mail cover Claude Code, Codex and Antigravity, the ones that people work in.
`ork run` and `ork consult` target these three, OpenCode and Kiro. Another harness is added to a job
when someone uses it there.

A harness's contract is a page under `docs/`, written before its code. It states, from a test
against the real CLI:

- which hook events it sends, and which it skips when a session is interrupted or killed;
- how an idle session is woken. The three above each take a message from another process into the
  session's own queue: Claude Code through a local socket, Codex through its app server, Antigravity
  through a local server that it runs. None of them needs a terminal multiplexer;
- what a command in its sandbox can read, write and lock, because agents call `ork` from there;
- how its no-write mode is switched on, with an attempted write that was refused. `ork consult`
  does not offer a CLI until this is shown;
- which account a child process runs under. `ork run` and `ork consult` say which one they used
  and never switch it on their own.

## Replacing the previous tool

The previous tool is also called `ork` and stays in daily use until this one covers it.

- **A temporary name.** This binary is installed as `ork2` until the switch. Hooks and messages use
  the name it was installed under, so an agent is never told to run the other one.
- **One job at a time, in this order:** the gate, presence, mail, delegation. `ork setup` arrives
  with the gate and grows with each job.
- **Each job switches over in one step.** The previous tool's hooks for a job are removed when this
  one's go in. Two gates cannot see each other's queue, and two mailboxes split the mail. For the
  same reason this hook refuses a heavy command behind the previous `ork gate`. Presence and mail
  switch together, because one hook of the previous tool serves both.
- **Nothing is imported.** The two keep their state in different directories.

The binary takes the name `ork` when all four jobs have switched. This section is deleted then.

## What ork does not do

- **Orchestrate swarms.** No rooms, halls, hordes, teams, presets, leads or sub-swarms.
- **Run autonomous loops.** No foundry, smelter, step runner or side missions.
- **Draw a terminal interface or drive a terminal multiplexer.**
- **Launch, name or wrap interactive sessions, or choose accounts for them.** The user starts a
  session; the hooks register it.
- **Keep a work board.** Work is tracked as issues on the forge.
- **Track quota, spending or balances.**
- **Synchronise between machines.**
- **Benchmark, rank or recommend models.**
- **Update itself.** A package manager replaces the binary, and `ork setup` rewires the hooks.

Moving something between this list and the first one is a change to this file, in a pull request
of its own that says what use justifies it.

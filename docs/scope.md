# Scope

`ork` lets coding agents from different vendors work on one machine and one codebase without
getting in each other's way. It does the five things below and nothing else. Read this before
adding a command, a store or a harness.

## What ork does

1. **Presence.** Every agent session on the machine is known by name, with its harness, account,
   project and worktree, whether it is working or idle, and a one-line caption of what it is
   doing. A session registers through its harness's hooks, however it was started. A session that
   starts in a worktree where another is already working is told so.
2. **Mail.** A session sends a message to another session, or to every session in a project,
   whatever harness or account either runs under. The message reaches an idle recipient without
   the user relaying it.
3. **The gate.** Heavy commands, such as full test suites, builds and project-wide checks, run one
   at a time across the machine. A hook refuses a heavy command started outside the gate.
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
| `ork status`       | Sessions, the gate queue and running delegations, as text or JSON.               |
| `ork focus`        | Set this session's one-line caption.                                             |
| `ork mail`         | Send, read, wait for and acknowledge mail.                                       |
| `ork gate`         | Run a heavy command when the gate is free.                                       |
| `ork run`          | Run a bounded task on another harness and model; follow it or steer it.          |
| `ork consult`      | Ask another model for a review or an investigation. It cannot edit.              |
| `ork models`       | List the exact model identifiers each installed CLI offers.                      |
| `ork paths`        | Show where `ork` keeps its state.                                                |

That is eleven of the twelve the gate allows. The MCP tools mirror `status`, `focus` and `mail`;
they offer nothing a command lacks.

## Rules that keep it small

- **State is derived where it can be.** Whether a session is working, idle or waiting comes from
  its hook events. Who shares a worktree comes from presence. Agents report neither.
- **A coordinator is a session, not a subsystem.** It reads `ork status` and sends mail like any
  other session.
- **Stores prune themselves.** Each store drops what has expired when it writes. There is no
  cleanup command.
- **One machine.** Nothing is synchronised between hosts.
- **Policy is a file.** Which harnesses and models a repository allows is configuration that
  `ork run` and `ork consult` read. It has no command of its own.
- **No terminal interface.** A host application draws what `ork status --json` reports, through a
  file under `adapters/`.

## Harnesses

Presence and mail come first for Claude Code, Codex and OpenCode. `ork run` and `ork consult`
target Codex, Antigravity, Claude Code, OpenCode and Kiro. Another harness is added when someone
uses it, and its contract is written down before its code.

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

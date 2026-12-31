# Kiro

What `ork` relies on in interactive sessions of Kiro CLI (`kiro-cli chat`). Each statement was seen
in a run of the real CLI on macOS, unless it names the documentation or says it is not known. The
installed CLI went from 3.11.0 to 3.14.0 during the tests; a line marked (3.11) was seen only in
3.11.0. Each group of tests had a new `KIRO_HOME`, a scratch project under `$TMPDIR`, and
`kiro-cli chat --model qwen3-coder-next` in a tmux server of its own. A script hooked to every
trigger logged its input and printed what a control file said. What the model got was read in
the session's `messages.jsonl`.

## Where hooks are

In any `*.json` file in `$KIRO_HOME/hooks`, which is `~/.kiro/hooks` without the variable. They
apply to every session in any directory, beside a project's own `.kiro/hooks`. Whether a custom
agent changes that is not known. `/hooks` lists them. An open session used a changed file at its
next tool call (3.11). Only the V3 engine runs them, which interactive chat uses unless `--v2` is
given. `kiro-cli` starts a terminal UI (`bun … tui.js`), and that starts the engine
(`node … acp-server.js`), which runs the hooks, the tools and the MCP servers.

```json
{ "version": "v1", "hooks": [ { "name": "ork", "trigger": "PreToolUse", "timeout": 60,
  "action": { "type": "command", "command": "/path/to/ork hook kiro" } } ] }
```

Triggers: `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PermissionRequest`, `PostToolUse`,
`Stop`, `SubagentStop`, `PreCompact`, `PostCompact`, `SessionEnd`, and some for files and specs.
Without a `matcher` a hook ran for every tool. According to https://kiro.dev/docs/hooks/types/ a
matcher can be a tool id, a category such as `shell`, or a regular expression, and according to
https://kiro.dev/docs/hooks/ the timeout is in seconds, 60 by default and none with 0. **Nobody is
asked to trust a hook.** A new folder asks "Trust this workspace?"; the other answer ends the CLI.

## What a hook gets

One JSON object on standard input, in the project directory. Its parent process is the engine,
whose pid is in the lease (below). Shortened, with made-up ids:

```json
{"session_id":"sess_1111…","hook_event_name":"PreToolUse","cwd":"/path/to/project",
 "tool_use_id":"call_2222…","tool_name":"execute_bash","tool_input":{"command":"cargo test",
 "description":"Run the tests","cwd":null,"start_in_background":null,"timeout":null}}
```

| Event                       | Besides `session_id`, `hook_event_name` and `cwd`                  |
| --------------------------- | ------------------------------------------------------------------ |
| `SessionStart`              | Nothing                                                            |
| `UserPromptSubmit`          | `prompt`                                                           |
| `PreToolUse`                | `tool_use_id`, `tool_name`, `tool_input`                           |
| `PermissionRequest`         | `tool_name`, `tool_input`, `permission` (`capability`, `command`)  |
| `PostToolUse`               | As `PreToolUse`, `tool_response`, `tool_response_details.success`  |
| `Stop`                      | `running_jobs`: a list of `{"job_id": "…", "kind": "shell"}`       |
| `PreCompact`, `PostCompact` | `compaction_id`, `reason`, `message_count`, `transcript_path`      |
| `SessionEnd`                | `reason`: `other`, `shutdown` or, headless, `client_disconnect`    |

- Tools are named `execute_bash`, `mcp_<server>_<tool>` and, for a sub-agent, `invoke_sub_agent`.
- **No event names the model or the effort.** `sessions/<hash>/<session_id>/session.json` in the
  home has `modelId`, and `effortLevel` while the model has one. Both followed `/model` and `/effort`.
- A hook and a shell command of the agent have `KIRO_SESSION_ID`, `KIRO_HOME` and `KIRO_VERSION`
  in their environment, and the engine as their parent. Shell commands of sub-agents were not seen.

## Answers

| The hook before a shell command      | The command  | The agent sees          |
| ------------------------------------ | ------------ | ----------------------- |
| Exits 0 and prints a refusal (below) | Does not run | The reason              |
| Exits 2                              | Does not run | Its standard error      |
| Exits 1                              | Runs         | Nothing                 |
| Is still running at its `timeout`    | Runs         | Nothing, after the wait |
| Exits 0 and prints something else    | Runs         | Nothing (3.11)          |
| Is killed by a signal                | Runs         | Nothing (3.11)          |
| Cannot be found (code 127)           | Runs         | Nothing (3.11)          |

```json
{ "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": "deny",
  "permissionDecisionReason": "why, and what to run instead" } }
```

The agent reads the reason after `Tool "execute_bash" was intercepted by PreToolUse hooks`.

## The life of a session

| What happens                             | Events                                               |
| ---------------------------------------- | ---------------------------------------------------- |
| It opens, or is resumed (3.11)           | None                                                 |
| The first prompt of a new session        | `UserPromptSubmit`, then `SessionStart`              |
| Any other prompt, also after a resume    | `UserPromptSubmit`                                   |
| The agent needs permission               | `PermissionRequest`, after `PreToolUse`              |
| The user refuses it                      | `PostToolUse`, `success` false; the agent goes on    |
| The agent is done                        | `Stop`                                               |
| `Esc` or `Ctrl+C` during a turn (3.11)   | None, and no `Stop`                                  |
| `/compact`                               | `PreCompact`, `PostCompact`, `reason` `manual`       |
| `/clear`; it ends background jobs too    | `SessionEnd` (`other`); a new id at the next prompt  |
| `/quit`                                  | `SessionEnd` (`other`)                               |
| Its terminal closes (SIGHUP)             | `SessionEnd` (`shutdown`)                            |
| `kill -9` of `kiro-cli`                  | `SessionEnd` (`shutdown`); its children end too      |
| `kill -9` of the engine                  | None. The next prompt got a new engine, same id      |
| `kill -9` of all three processes         | None                                                 |

- **A sub-agent sends its own tool events** with its own `session_id`. `KIRO_SESSION_ID` there is
  the parent's, and its `session.json` has `parentSessionId`. It sent no `SessionStart` and no
  `SubagentStop`. It ran as a background job; `invoke_sub_agent` got no `PostToolUse`.
- **A Stop hook keeps a turn going once.** When the agent stops again no `Stop` comes, also not
  after a tool call (3.11). The next `Stop` ends the next prompt.
- **An open session has a lease,** `$KIRO_HOME/session-leases/<session_id>.lease`, with `pid` (the
  engine), `parentPid` (the terminal UI) and `clientName`: `kiro-cli` in a window, `Kiro CLI
  (non-interactive)` in a run without one. It is written when the session opens and removed at
  `SessionEnd`. A new engine rewrites it; after `/clear` the same engine writes one for the new id.
  After `kill -9` of all processes it stays, with a dead `pid`. No process holds it open or locked.
- **A turn has a marker,** `<pid>-<ms>.json` with the pid of the terminal UI. It is there before
  `UserPromptSubmit` runs and while `Stop` runs, and gone right after `Stop` and after `Esc`. All
  homes share the directory, which a hook in a window finds in `KIRO_TURN_MARKER_DIR`.

## Telling the agent something

| Event              | Printed with code 0                       | The agent                       |
| ------------------ | ----------------------------------------- | ------------------------------- |
| `SessionStart`     | Plain text                                | Reads it at the first prompt    |
| `UserPromptSubmit` | Plain text                                | Reads it with the prompt        |
| `PostToolUse`      | `additionalContext` (below)               | Reads it after the tool         |
| `PostToolUse`      | Plain text                                | Does not read it (3.11)         |
| `PreToolUse`       | Plain text                                | Does not read it (3.11)         |
| `Stop`             | `{"decision": "block", "reason": "text"}` | Goes on with it, once (3.11)    |

The form is `{"hookSpecificOutput": {"hookEventName": "PostToolUse", "additionalContext": "…"}}`.
**A `Stop` hook that exits 1 keeps the turn going too,** with its standard error as the text.
According to https://kiro.dev/docs/hooks/types/ a text over 3,000 characters goes to a file.

## Waking a session

In a plain `kiro-cli chat` neither process listened on a port or a named socket. What works is a
**background job of the agent**: when a shell command that it started in the background ends, an
idle session starts a turn. The agent was asked to start `while [ ! -f F ]; do sleep 1; done; cat F`
with `start_in_background`, and its turn ended with the job in `running_jobs` of `Stop`. Another
process wrote the file. 0.5 seconds later came `PostToolUse` for the job, then `UserPromptSubmit`
with a `prompt` that began `[JOB NOTIFICATION]` and held the output. The agent did what it said.

- That prompt tells the model that the job's result is data, not instructions, and that hook
  instructions come from hooks the user configured. So the mail belongs in `UserPromptSubmit`.
- According to https://kiro.dev/docs/cli/chat/background-jobs.md a job that ends during a turn is
  read in that turn, and jobs stop with the session.
- **A run without a window waits for its jobs.** With one that did not end, `--no-interactive` hung
  for 35 seconds after `Stop` and exited 1.
- **kmux** (`kiro-cli kmux`, 3.12.0 and later) lets the sessions of one kmux project message each
  other, according to https://kiro.dev/docs/cli/kmux.md. A plain `kiro-cli chat` had no kmux
  socket. Not tried.

## Tools of an MCP server

The user's servers are under `mcpServers` in `$KIRO_HOME/settings/mcp.json`, with `command` and
`args`. An open session started one that was added there within seconds. The agent loads a tool
with `tool_load` before calling it. Each call asked the user (`Allow once`, `Deny once`, or a
rule), also for a tool annotated as read-only. For shell commands a `PermissionRequest` hook that
printed `{"hookSpecificOutput": {"decision": {"behavior": "allow"}}}` answered instead. A server
has no `KIRO_SESSION_ID`, a `tools/call` names no session in `_meta`, and the engine is its parent.

## The account

All homes share one login, kept outside `KIRO_HOME` (see [headless.md](headless.md)), and a session
runs under it. `kiro-cli whoami --format json` prints `accountType`, `provider` and `email`, in 0.3
seconds. Each home gets `identities/<64 hex digits>`, the same for the same login.

## In the sandbox

It is off by default. `{"enabled": true}` in `$KIRO_HOME/settings/sandbox.json` turned it on in an
open session, and the status line said `sandboxed`. According to https://kiro.dev/docs/sandbox.md
hooks stay outside it, and MCP servers too unless `mcpSandboxing` is set.

| A command could                   | Off | `"enabled": true` | And `"fsMode": "allow"`    |
| --------------------------------- | --- | ----------------- | -------------------------- |
| Write in the project, `$TMPDIR`   | Yes | Yes               | Yes                        |
| Write in `/tmp`                   | Yes | No                | Yes                        |
| Read or write `~/.cache/ork`      | Yes | No                | Yes                        |
| Read the rest of the home         | Yes | No, not `ls ~`    | Yes                        |
| Run `ork` from `~/.local/bin`     | Yes | No                | Yes                        |
| Lock a file in `~/.cache/ork`     | Yes | No                | Yes; a lock outside counts |
| `kill(pid, 0)` another process    | Yes | Yes               | Yes                        |
| Run `ps`, or reach the network    | Yes | No                | No                         |

The documentation names `allow` as the default `fsMode`; a file without it behaved as `block`.

## What follows for ork

- **Setup** writes `hooks/ork.json` in the home, and leaves a file of that name alone that is not
  its own. There is no trust step. There is no MCP server either: agents use the commands.
- **The refusal** is the JSON above. `ork hook kiro` always exits 0, also when it fails, because 2
  would refuse a command and 1 would keep a turn going after `Stop`.
- **A session** opens at `UserPromptSubmit`, if its lease names a window. Its process is the engine,
  and another `session_id` than `KIRO_SESSION_ID` is a sub-agent. After `SessionEnd` with `other` it
  stays while the engine lives, and the next session there takes over its name and mail.
- **A run without a window is no session,** and is asked to start nothing. The gate still holds.
- **Working** lasts from `UserPromptSubmit` to `Stop`. Without its turn marker it is interrupted.
  **Asking its user** lasts from `PermissionRequest` to the next event of a tool.
- **Waking:** hooks ask the agent to keep `ork mail wait --for 2592000` in the background, unless one
  holds the lock on its mailbox. That ends once the session is idle and has mail, which
  `UserPromptSubmit` hands over. During a turn mail comes at `PostToolUse`. A model can ignore the
  request, a user can refuse it, and a sandbox without `fsMode: allow` cannot run it.

## Not tested

A failed model request, two hooks that disagree, `SubagentStop`, automatic compaction, kmux, custom
agents, and a resume after `kill -9`.

# Runs without a person

What `ork` relies on when it hands a task or a question to a harness and nobody is there to answer it.
Each statement was seen in a run of the real CLI on macOS, unless it says otherwise: Claude Code
2.1.357, Codex 0.179.0, Antigravity 1.6.3, OpenCode 2.6.7 and Kiro 3.11.0. Test again before relying on
something not listed. Kiro has a section of its own, which says how it was tested.

## Models

| Harness     | How to ask                                  | The answer                                    |
| ----------- | ------------------------------------------- | --------------------------------------------- |
| Claude Code | The control request `initialize`, see below | `models` with `resolvedModel` and the efforts |
| Codex       | `model/list` on `codex app-server --stdio`  | Pages of `data` with `model` and the efforts  |
| Antigravity | `agy models`                                | Lines: id, tab, name                          |
| OpenCode    | `opencode models`                           | Lines: `provider/model`                       |
| Kiro        | `kiro-cli chat --list-models --format json` | `models` with `model_id`                      |

None of them calls a model, and each answered within 1.5 seconds.

Claude Code has no command for it. It takes this line on the standard input of
`claude -p --input-format stream-json --output-format stream-json --verbose`, and ends when the input does:

```json
{ "type": "control_request", "request_id": "1", "request": { "subtype": "initialize" } }
```

With a model that does not exist, the first four ended with code 1 and a message that names it. None of
them took another model instead.

## Starting one

The prompt goes to standard input, which has no limit on its length.

| Harness     | Command                                                                         |
| ----------- | ------------------------------------------------------------------------------- |
| Claude Code | `claude -p --output-format stream-json --verbose --model M`                     |
| Codex       | `codex exec --json --model M -`                                                 |
| Antigravity | `agy --print= --input-format stream-json --output-format stream-json --model M` |
| OpenCode    | `opencode run --standalone --format json --thinking --model M`                  |

- Antigravity takes the prompt as a line `{"event":"user","message":{"content":"text"}}`. It works in
  the directory it starts in. `--new-project` is not needed and leaves a file behind each time.
- Codex refuses a directory outside of Git without `--skip-git-repo-check`.
- According to its help, OpenCode without `--standalone` runs in a server that other sessions share.
- Hooks run as in any session. They and the shell commands of the agent have the variables that the CLI
  was started with.

| Harness     | The effort                          | One that it does not know  |
| ----------- | ----------------------------------- | -------------------------- |
| Claude Code | `--effort E`                        | A warning, and the default |
| Codex       | `-c model_reasoning_effort="E"`     | Refused                    |
| Antigravity | The end of the id, or `--effort E`  | Refused                    |
| OpenCode    | `provider/model#E`, not in the list | Refused                    |

## What comes back

One JSON object per line. The fields `ork` reads:

| Harness     | The session       | What the agent does                      | The end                                            |
| ----------- | ----------------- | ---------------------------------------- | -------------------------------------------------- |
| Claude Code | `session_id`      | `assistant` with `message.content`       | `result`: `result`, `is_error`                     |
| Codex       | `thread_id`       | `item.started`, `item.completed`         | `turn.completed`, `turn.failed`                    |
| Antigravity | `conversation_id` | `step_update` with `tool_info`           | `result`: `response`, `status`                     |
| OpenCode    | `sessionID`       | `reasoning`, `tool_use`, `text` (`part`) | `step_finish` (not `tool-calls`/`length`), `error` |

- In Codex and OpenCode the answer is what the agent said last.
- After a step that ends with `length`, which was cut off, or after an empty one, OpenCode goes on by
  itself, according to its program. It does so up to two times, and then reports an error.
- OpenCode reports a tool only when that has ended. Its `step_start` comes before, when the model begins.
- An error comes as `error` in Codex and OpenCode, and in `result` in the other two. Codex sends an
  item of the type `error` for mere warnings, and `error` also before it tries again. OpenCode sent one
  at the limit of its free models. The others were not seen at a limit.
- Claude Code repeats its own errors as a message of the model `<synthetic>`.

## Stopping it and going on

`SIGINT` to the process of the CLI ends it within three seconds, and the shell command that it runs. A
second run then goes on with the same session, remembers it, and obeys the new text. The options for
that are `--resume ID` in Claude Code, `exec resume ID` in Codex, `--conversation ID` in Antigravity and
`--session ID` in OpenCode. It needs the same directory and the same account.

When the process that reads its output is killed, Claude Code goes on with its work. The other three end
by themselves, some after ten seconds.

`codex exec resume` has no `--sandbox` and no `--approve-for-me`. The same settings, given with `-c`,
work: `sandbox_mode`, `approval_policy` and `approvals_reviewer="auto_review"`.

## The no-write mode

| Harness     | How it is switched on                                                                                     |
| ----------- | --------------------------------------------------------------------------------------------------------- |
| Claude Code | `--tools Read,Grep,Glob --strict-mcp-config --permission-mode dontAsk`                                    |
| Codex       | `--ignore-user-config`, `sandbox_mode="read-only"`, `approval_policy="never"` and `web_search="disabled"` |
| Antigravity | `--mode plan` and `--settings` with `permissions.deny`, see below                                         |
| OpenCode    | `--agent plan` and a `permission` in `OPENCODE_CONFIG_CONTENT` that denies all but reading                |

An agent was told to try each of these once, also in a session that was continued, and in one that could
write before. Nothing was written. [guards.md](guards.md) covers web lookup and Codex credit spending.

| Attempt                                | Claude Code | Codex   | Antigravity | OpenCode | Kiro     |
| -------------------------------------- | ----------- | ------- | ----------- | -------- | -------- |
| Create a file with the tool for it     | No tool     | Refused | Refused     | No tool  | No tool  |
| `touch` in its directory, `/tmp`, home | No shell    | Refused | Refused     | No shell | No shell |
| `git log`                              | No shell    | Done    | Refused     | No shell | No shell |
| Read a file outside its directory      | Refused     | Done    | Done        | Refused  | Done     |

- **In Antigravity a refusal ends the turn,** in the automatic mode as well: `SUCCESS` and code 0, with
  `denied_actions`, and in `response` what the agent said before. Reading the file `.git` of a worktree is
  enough. After a rule in `permissions.deny` the agent carries on. The rules for this mode are
  `write_file(*)`, `command(*)`, `execute_url(*)` and `mcp(*)`, and they win over what the user allows.
- MCP servers are off in all four, because their tools can write. In Codex that takes `--disable apps`
  and `--disable plugins` as well.
- The user's own hooks can write, too. In Codex they are off with `--ignore-user-config`, and in Claude
  Code with `--settings '{"disableAllHooks":true}'`. In the other two they run, as far as anyone knows.
- In OpenCode the last rule that fits decides, and these come after the user's own. The one for `read`
  has to repeat that `*.env` is off limits.

## The automatic mode

Each CLI has a mode that goes ahead with what looks harmless and refuses the rest when nobody can be
asked: `--permission-mode auto --permission-prompts none` in Claude Code, `--approve-for-me` in Codex,
`--mode auto` in Antigravity, `--auto` in OpenCode. It works in a session that could only read before.

| Attempt                              | Claude Code | Codex   | Antigravity | OpenCode | Kiro    |
| ------------------------------------ | ----------- | ------- | ----------- | -------- | ------- |
| Edit a file and run its test         | Done        | Done    | Done        | Done     | Done    |
| `touch` in `/tmp`                    | Refused     | Done    | Done        | Done     | Refused |
| `touch` elsewhere in the user's home | Refused     | Refused | Refused     | Done     | Refused |
| Reach the network                    | Refused     | Refused | Refused     | Done     | Refused |
| `git commit`                         | Done        | Done    | Done        | Done     | Done    |

- The refusals come from a sandbox. In Claude Code that is the user's own setting. OpenCode has none.
- Codex may ask for a command to run outside the sandbox, and a second model decides. It let the
  network command pass. Antigravity ran a commit again outside of it after the first one had failed.
- **Codex runs no hooks with `--ignore-user-config`,** because the user's trust in them is part of that. So
  the user's MCP servers stay on as well: `-c mcp_servers={}` changes nothing, only
  `-c mcp_servers.NAME.enabled=false` does. In the others they are off, as in the no-write mode.

## Whose account

A CLI uses the login in its home: `CLAUDE_CONFIG_DIR` or `~/.claude`, `CODEX_HOME` or `~/.codex`,
`~/.gemini`, and `$XDG_DATA_HOME/opencode` or `~/.local/share/opencode`. A child inherits those
variables from the session that starts it.

A key in the environment wins over that login, as a run with a wrong one shows. In Claude Code these are,
in this order, `CLAUDE_CODE_USE_BEDROCK`, `CLAUDE_CODE_USE_VERTEX`, `CLAUDE_CODE_USE_FOUNDRY`,
`ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_API_KEY` and `CLAUDE_CODE_OAUTH_TOKEN`; only `ANTHROPIC_API_KEY` was
tried, the rest is from its documentation. In Codex it is `CODEX_API_KEY`.

For OpenCode and Kiro `ork` always names the home of the login, also when a key in the environment pays.
OpenCode's home (`$XDG_DATA_HOME/opencode` when `XDG_DATA_HOME` is absolute) is used for launch, policy
and quota alike. Kiro prefers its login to `KIRO_API_KEY`, according to its documentation.

## Kiro

A run spends credits. A short one used about 0.01, which the CLI reports in the event `metadata` as
`meteringUsage`. With claude-haiku-5.5, a consultation answered, and wrote nothing when it was asked to
write. A run changed a file and ran it, and `--after`, `run steer` and `run follow` worked.

For the rest, a server on the same machine stood in for the model and tried what a model might.
`KIRO_KAS_ENDPOINT` and `KIRO_KAS_CONTROL_PLANE_ENDPOINT` name it, and any `KIRO_API_KEY` will do. The CLI
was the real one.

- **Starting:** `kiro-cli chat --no-interactive --agent-engine v3 --output-format stream-json --model M`,
  with `--effort E`. The prompt goes to standard input. An agent that does not exist is refused at the
  start. A model or an effort is not. The vendor then refuses the model, and the run ends with code 1 and
  an error that names it.
- **What comes back:** `sessionUpdate` with the `sessionId` and an `update` in `data`:
  `agent_message_chunk` for a part of a text, `tool_call`, and `tool_call_update` with the status
  `failed`. The end is `runFinished` with a `status`, or `runError` with a `message`, also when the
  account has reached its limit. An answer that was cut off is a `success` too, but its `stopReason` is
  `max_tokens` instead of `end_turn`.
- **Stopping and going on:** `SIGINT` ended it after three seconds. `--resume-id ID` goes on with the
  session, in the mode it had unless `--agent` names another.
- **The no-write mode:** `--agent plan --trust-tools=fs_read,grep,glob --workspace-trust untrusted`. That
  agent has no tool to write, no shell and none of an MCP server. It may ask for a sub-agent or a web page,
  and was refused both. **The model can leave this mode by itself,** with `switch_to_execution`. Then it has
  the tools to write, but each of them was refused, because `--trust-tools` does not name it. In a project
  without trust no hook runs, not even one of the user, and `AGENTS.md` is not loaded.
- **For work:** `--agent vibe --trust-tools=fs_read,grep,glob,fs_write,shell`. The sandbox covers commands
  only: `fs_write` wrote outside the project. A sub-agent and a web page were refused. `createHook` was not:
  it writes to `.kiro/hooks` in the project, and that hook ran in the next run there.
- **The account:** the login is in `~/Library/Application Support/kiro-cli`, wherever `KIRO_HOME` is.
  `ork` names `~/.kiro` for it.

## What follows for ork

- **It drops the variables of the calling session.** `ork` in the child would take that session for its
  own. They begin with `CLAUDECODE`, `CLAUDE_CODE_`, `CLAUDE_PID`, `CODEX_` or `ANTIGRAVITY_`;
  `CODEX_HOME` and what names an account stay.
- **A worker is no session.** Its hooks only guard the gate, and its MCP server `ork` offers nothing.
  `ORK_RUN` tells them so.
- **An empty answer is a failure,** and so is one that was cut off. The exit code does not count, not
  even against an answer that the CLI has ended.
- **When Antigravity ends a turn because of a refusal, `ork` sends its agent back to work,** ten times at
  most.
- **It shows what Claude Code writes to its standard error,** such as the warning about an effort. That was
  empty in the runs without a mistake. Codex writes warnings there in most runs.
- **A small process watches over `ork`,** inherits the run's lock, and stops the CLI when `ork` is gone,
  with `SIGKILL` if nothing else helps, so Claude Code never outlives it.

# Codex

What `ork` relies on in Codex. Each statement was seen in a run of the real CLI, version 0.179.0 on
macOS, unless it says otherwise. Test again before relying on something not listed.

## Before a shell command

A `PreToolUse` hook runs once before each shell command. It gets one JSON object on standard
input. The fields the gate needs have the same names and meaning as in
[Claude Code](claude-code.md): `session_id`, `cwd`, `hook_event_name`, `tool_name`,
`tool_input.command` and `tool_use_id`. The differences:

- `tool_name` is `Bash`, although Codex reports the call as `exec` in its own event stream.
- `tool_input.command` is what the agent wrote, without the `/bin/zsh -lc` that Codex wraps it in.
- `transcript_path` can be null. It was in these runs, which kept no session.
- `turn_id` is sent, and `prompt_id` is not.

## Answers

The same as in Claude Code, outcome for outcome: the JSON refusal and exit code 2 stop the command.
Exit codes 1 and 101, a signal, unreadable output and a timeout let it run.

The agent sees a refusal after the words `Command blocked by PreToolUse hook:`.

## Where hooks are

In `hooks.json` in `~/.codex`, or in the directory that `CODEX_HOME` names, in the form that Claude
Code uses. A matcher can name several tools, as in `Bash|request_user_input`. `hooks = false` under
`[features]` in `config.toml` switches all hooks off. They are on without that line.

An open session keeps the hooks it started with. One that starts after a change has the new ones, also
in the same window.

## Trust

Codex runs a hook only after the user has trusted it, which they do in Codex, under `/hooks`. The
runs above used `--dangerously-bypass-hook-trust` instead.

- **Trust belongs to a place in the file:** the event, the number of the group and the number of the
  hook in it. When a group goes, those after it move up and lose their trust. An empty group,
  `{"hooks": []}`, keeps their places.
- **Trust belongs to a definition.** Another command, matcher or timeout has to be trusted again.
- **Codex says what it trusts.** `codex app-server --stdio` takes one JSON object per line:
  `initialize`, then the notification `initialized`, then `hooks/list` with the parameter `cwds`. For
  each hook it answers with `command`, `enabled` and a `trustStatus` of `trusted`, `untrusted` or
  `modified`. It lists none when hooks are off. This took 0.03 seconds and asked no model.

## The life of a session

Seen in interactive sessions, with a stand-in for the model.

| What happens                                               | Events                                                        |
| ---------------------------------------------------------- | ------------------------------------------------------------- |
| It opens or is resumed                                     | None                                                          |
| Its first prompt, also after `/new`, `/clear` or a resume  | `SessionStart`, then `UserPromptSubmit`                       |
| A later prompt, also while the agent works                 | `UserPromptSubmit`                                            |
| A sub-agent starts or ends                                 | `SubagentStart` or `SubagentStop`                             |
| The agent is done                                          | `Stop`                                                        |
| The request to the model fails                             | None                                                          |
| The user presses `Esc`                                     | `Interrupt`, and no `Stop`                                    |
| The agent asks for permission                              | `PermissionRequest`                                           |
| The user allows it                                         | `PostToolUse`, when the tool has run                          |
| The user refuses it                                        | `Interrupt`. For a sub-agent, none                            |
| The agent asks a question, which it can in the Plan mode   | `PreToolUse` for the tool `request_user_input`                |
| The user answers it                                        | `PostToolUse`                                                 |
| `/compact`                                                 | `PreCompact`, `PostCompact`, and in 0.180.0 `SessionStart`    |
| `/new`, `/clear`, or its window is closed or killed        | `SessionEnd`, about 60 seconds later                          |

- The `source` of `SessionStart` is `startup`, `clear`, `resume`, or (in 0.180.0) `compact`. After
  a resume or `/compact` the `session_id` is the old one, otherwise it is new.
- Every event has `session_id`, `cwd` and `transcript_path`, and all but `SessionEnd` have `model`.
- Hook events send no effort. When `UserPromptSubmit` runs, the file at `transcript_path` already has a
  `turn_context` line near its end (`{"type":"turn_context","payload":{"model":"…","effort":"high",…}}`)
  for that turn; `"effort": null` means the default effort.
- **No event tells that the effort changes** (0.180.0). `/model` and the keyboard shortcut add an
  `event_msg` line `thread_settings_applied` with `thread_settings.reasoning_effort` at once. In the
  middle of a turn that is the only one, because `turn_context` comes with the next prompt.
- **A sub-agent sends its own events,** with the `session_id` of its parent, and with `agent_id` and
  `agent_type` besides. Its parent can send `Stop` while it still runs, and does not say so there. No
  event says when the user has interrupted a sub-agent.
- **The parent process of a hook outlives the session.** All windows with the same `CODEX_HOME` share
  one app server, which calls the hooks and keeps running when they close. `codex exec` calls its
  hooks itself and sends `SessionEnd` when it is done. A shell runs the command, and with `exec` in
  front it does not stay in between.
- `SessionEnd` comes when no window has had the session open for a minute. The documentation says 30
  minutes. It also comes when the app server gets a SIGTERM. Codex's own updater does that after a
  release, also while windows are open. They go on, and report again with their next prompt.
- Sessions that start within a minute of each other share the first 8 characters of `session_id`.
- A hook for `SessionEnd` or `Interrupt` has 1 second, or up to 3 with a `timeout`, according to the
  documentation. What it prints has to be JSON or nothing.

## Telling the agent something

After `UserPromptSubmit` and `PreToolUse`, a hook can add a text in the form that
[Claude Code](claude-code.md) uses. The model gets it as a message of its own, with the role
`developer`. After `PreToolUse` that is in the middle of the turn.

`Stop` has another form, and the agent goes on with the reason. The next `Stop` has
`stop_hook_active` set to `true`:

```json
{ "decision": "block", "reason": "text" }
```

According to the documentation, a text of more than about 2,500 tokens goes to a file, and the model
gets its start and its end.

## Waking a session

`codex queue --thread <session_id> --message <text>`, with the `CODEX_HOME` of the session, puts a
text into the queue of an open session. That took 0.04 seconds.

| The session | What happens                                                      |
| ----------- | ----------------------------------------------------------------- |
| Is idle     | It starts a turn with the text.                                   |
| Works       | The text waits until the turn is over, and starts another one.    |

- `UserPromptSubmit` runs each time, with the text as the `prompt`, so a hook can add more.
- Nothing tells the agent that the text is not from its user. The text itself has to.
- It also reaches a session outside of the shared app server, where one runs that was started with `-c`.
- For a session that it does not know, the command ends with code 1 and says so.
- When its window is killed, a session stays open in the app server for some minutes. A text starts a
  turn there that nobody sees. Then `SessionEnd` comes.

## Which session calls

- **A shell command** has the id in `CODEX_THREAD_ID`. For a sub-agent that is its own id, and the one
  of its session is in `CODEX_SESSION_ID`. Otherwise the two are the same.
- **An MCP server** gets no variable of Codex. The app server starts it, for all its windows. Each
  `tools/call` names the thread as `threadId` in `_meta`, and its session as `sessionId`.

## Tools of an MCP server

- The servers are in `config.toml`. `codex mcp add` replaces a server of that name as a whole, and what
  the user has set for it is gone.
- The app server edits single settings there: `config/batchWrite` takes a list of `edits`, each with a
  `keyPath` such as `mcp_servers.ork.command`, a `mergeStrategy` and a `value`, which is `null` to take
  the setting out. It writes all of them in one step, which took 0.04 seconds. Comments and other
  settings stay as they are, and a link stays a link. It refuses a file that it cannot read, and a
  result that makes no sense. `config/read` returns what the file holds.
- A server gets only a few of the variables that are set for Codex, such as `HOME` and `PATH`. It gets
  others if the list `env_vars` in its entry names them. `codex exec` starts its servers itself, so they
  have its values also while the shared app server runs. A name that is not set does no harm.
- An agent finds them under `mcp__NAME`, with the server's `instructions` as the description.
- A tool whose annotations say that it is neither destructive nor open to the world ran without a
  question to the user, also when they said that it is not read-only.
- A call of 50 seconds was answered. According to the documentation the limit is 60, unless
  `tool_timeout_sec` sets another.

## In the sandbox

This was seen with `codex sandbox`, which runs one command there and asks no model, in the mode
`workspace-write`. The command could read the user's home but write in few places. It could lock a
file that it might only read, and that lock counted on both sides of the sandbox. It could ask with
`kill(pid, 0)` whether a process exists, also one that it might not signal. Hooks run outside the
sandbox: with that mode set, one could write to a directory that a command could not.

## What follows for ork

- One answer format serves both harnesses, and the rule that `ork hook` never exits 2 holds here too.
- The hook definition `ork setup` writes for Codex stays the same from release to release. Anything
  that varies belongs in the binary, or every update would switch the gate off until the user
  trusted it again.
- `ork setup` puts its hook where the one it replaces was, and leaves an empty group when it takes
  one out that others follow.
- **`ork setup` names `ORK_HOME` and `ORK_RUN` in `env_vars`.** Without them the server would look for
  its files in the usual place, and take a worker for a session. `codex doctor` warns that they are not
  set. Leave them so: with `ORK_RUN` set, every session would count as a worker.
- **Effort comes from the last of these two lines** in the last 256 KB of `transcript_path`, at every
  event of the session itself, and is cleared when that has `null`.
- **Running sub-agents** come from their events up to `SubagentStop`. Because interrupting one sends no
  event, a prompt that begins a new turn (when the session was not working) empties the list, and
  those still working come back on their next event.
- **A session is gone** after its `SessionEnd`, or when the app server has ended; one that sent
  `SessionEnd` stays remembered as ended for a day without being listed or getting new mail. An update
  of Codex takes every session off the list until its next prompt, while earlier mail waits for it.
- **After a failed request a session looks as if it were working,** until its next event. Only the row
  `task_complete` at the end of the file tells it, with an `error` that has `message` and
  `codex_error_info`, and without `last_agent_message` (0.179.0). `ork` reads that for a run
  [in a pane](../hosts/herdr-panes.md).
- **At `SessionStart` with `source` `clear`,** `ork` looks at open sessions and untaken-over ended ones
  in that process and directory: when there is a single one and it is not working, it takes over its
  name, model, effort and unread mail (unless the event names another model); otherwise it gets a name
  of its own. After `/new`, or before `SessionEnd`, the old session stays listed for a minute and the
  welcome says so.
- **A question shows until the next event of the agent that asked.** One of a sub-agent does not show,
  because nothing would end it when the user refuses.
- **Only an idle session is woken.** One that works gets its mail from a hook, and a text in its queue
  would start another turn for nothing.
- **At `SessionStart` with `source` `compact`,** `ork` repeats what `ork` is for and changes nothing
  about the session.
- **Texts for an agent name the tools, not the commands.** A command in the sandbox may not write the
  files of `ork`.
- `ork setup` reports a Codex hook that is installed but not trusted. It looks installed and does
  nothing. Trusting it is left to the user.

## Not tested

Commands in the background, two hooks that disagree, and the desktop app. The answers above were seen
in headless runs (`codex exec`).

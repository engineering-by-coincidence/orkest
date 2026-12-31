# Claude Code

What `ork` relies on in Claude Code. Each statement was seen in a run of the real CLI, version
2.1.355 or 2.1.357 on macOS, unless it says otherwise. Test again before relying on something not listed.

## Where hooks are

In `settings.json`, in the home of an account: `~/.claude`, or the directory that
`CLAUDE_CONFIG_DIR` names. An open session picks up a changed hook within seconds. That was seen in
a headless run with the settings of a project, and in an interactive session with the user's own.
`"disableAllHooks": true` in the same file switches every hook off.

## Before a shell command

A `PreToolUse` hook with the matcher `Bash` runs once before each shell command. It gets one JSON
object on standard input. The fields the gate needs:

| Field                | Holds                                                 |
| -------------------- | ----------------------------------------------------- |
| `session_id`         | The session, as a UUID.                               |
| `cwd`                | The directory the command will run in, absolute.      |
| `hook_event_name`    | `PreToolUse`.                                         |
| `tool_name`          | `Bash`.                                               |
| `tool_input.command` | The command line, as the agent wrote it.              |
| `tool_use_id`        | This one call.                                        |

It also sends `transcript_path`, `permission_mode`, `model`, `effort`, `prompt_id` and
`context_window`. Read what is needed and ignore the rest.

A command that runs in the background sends the same event. So does one from a sub-agent, with the
`session_id` of its parent, and with `agent_id` and `agent_type` besides.

## Answers

| The hook                                 | The command   | The agent sees                       |
| ---------------------------------------- | ------------- | ------------------------------------ |
| Exits 0 and prints nothing               | Runs          | Nothing                              |
| Exits 0 and prints a refusal (below)     | Does not run  | The reason                           |
| Exits 2                                  | Does not run  | The hook's command line and stderr   |
| Exits 1 or 101                           | Runs          | Nothing                              |
| Is killed by a signal                    | Runs          | Nothing                              |
| Exits 0 and prints something else        | Runs          | Nothing                              |
| Is still running at its `timeout`        | Runs, mostly  | Nothing                              |

**One command was refused at the `timeout`** of its hook, in an interactive session with 2.1.357: "In this
session a call is refused when one of its PreToolUse hooks times out". What sets such a session apart is
not known. In nine others the command ran.

A refusal, whose reason the agent sees after `PreToolUse:Bash hook error:` (so write a full sentence):

```json
{ "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": "why, and what to run instead" } }
```

## The life of a session

Seen in interactive sessions.

| What happens                                             | Events                                                                               |
| -------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| It opens                                                 | `SessionStart` with the `source` `startup`                                           |
| It is resumed                                            | `SessionStart` with the `source` `resume` and the same `session_id`                  |
| `/clear`                                                 | `SessionEnd` (`reason` `clear`), then `SessionStart` (`source` `clear` and a new id) |
| `/compact`                                               | `SessionStart` with the `source` `compact` and the same id                           |
| The user sends a prompt, also while the agent works      | `UserPromptSubmit`                                                                   |
| The agent goes on because background work has ended      | `UserPromptSubmit`                                                                   |
| A sub-agent starts or ends                               | `SubagentStart` or `SubagentStop`                                                    |
| The agent is done                                        | `Stop`                                                                               |
| The request to the model fails                           | `StopFailure`, and no `Stop`                                                         |
| The user presses `Esc`                                   | `Interrupt`, and no `Stop`                                                           |
| The agent asks for permission or asks a question         | `PermissionRequest`, and `Notification` 6 seconds later                              |
| The user allows it, or answers                           | `PostToolUse` or `PostToolUseFailure`, when the tool has run                         |
| The user refuses it with `Esc`                           | `Interrupt`. For a sub-agent, its `SubagentStop`                                     |
| The user refuses it with a comment                       | None. The agent goes on with the comment                                             |
| Another hook blocks the prompt                           | `UserPromptSubmit`, and nothing after it                                             |
| It is closed, by `/exit`, a signal or a closed terminal  | `SessionEnd`                                                                         |
| It is killed with `kill -9`                              | None                                                                                 |

- Every event has `session_id`, `cwd` and `transcript_path`. Most have `model` (including those that
  end a turn) and, if it has levels, `{"effort": {"level": "high"}}`; `SessionStart` lacks `effort` and
  can lack `model`, and `UserPromptSubmit` lacks both. With a custom title, Claude Code reports
  `session_title` at `SessionStart` and [`UserPromptSubmit`](https://code.claude.com/docs/en/hooks#userpromptsubmit-input).
- **No event tells that the effort changes between two turns** (2.1.358). `/effort` and the model picker
  add a `user` row with `rowSource` `local` to the transcript at once, such as `Set effort level to
  max …`. The keyboard shortcut leaves nothing, so the next tool call or `Stop` is the first to tell.
- `Stop` lists in `background_tasks` what still runs, each with an `id`, a `type` (`shell` or
  `subagent`) and a `status`. When a sub-agent there ends, the session goes on.
- **A sub-agent sends its own events,** with the `session_id` of its parent, `agent_id`, and (on
  `SubagentStart`, `SubagentStop` and most others) `agent_type`. Its parent can send `Stop` while it
  asks the user something. A `SubagentStop` without an `agent_type` can follow an ordinary turn.
- A second window with the same session has the same `session_id`. It sends `SessionStart` and, when
  it closes, `SessionEnd`, while the first one goes on.
- The parent process of a hook is the `claude` process of its session, also in the background
  (`claude --bg`) and in a headless run. That needs `exec` in front of the command: a shell runs it,
  and some shells stay in between.
- A `SessionEnd` hook has 1.5 seconds, according to the documentation, unless its entry has a `timeout`.

## Telling the agent something

A hook can add text for the agent. At `SessionStart` and `UserPromptSubmit` it can also set
`sessionTitle` alone or alongside `additionalContext` in the following object.

```json
{ "hookSpecificOutput": { "hookEventName": "UserPromptSubmit", "additionalContext": "text" } }
```

| Event              | The agent                                                              |
| ------------------ | ---------------------------------------------------------------------- |
| `UserPromptSubmit` | Reads it with the prompt.                                              |
| `PreToolUse`       | Reads it in the middle of its turn, around that tool call.             |
| `Stop`             | Goes on with it. The next `Stop` has `stop_hook_active` set to `true`. |

According to the documentation, a text of more than 10,000 characters goes to a file, and the agent
gets the start of it. When `Stop` hooks have kept the agent going 8 times without a tool call in
between, the turn ends at the ninth, and what a hook says there is lost.

## Waking a session

A session takes messages from others on a Unix socket. Its hooks, commands and MCP servers have the
path in `CLAUDE_CODE_MESSAGING_SOCKET`. A message is one line of JSON:

```json
{ "type": "user", "from": "sender", "message": { "role": "user", "content": "text" } }
```

| The session            | What happens                                                       |
| ---------------------- | ------------------------------------------------------------------ |
| Is idle                | It starts a turn with the text.                                    |
| Works                  | The agent reads the text when the tool call that runs is done.     |
| Waits for a permission | The text waits for the answer. `Esc` starts a turn with it at once. |

- `UserPromptSubmit` runs each time, with the text as the `prompt`, so a hook can add more.
- A `Stop` hook can write to the socket of its own session. That starts a new turn when this one ends.
- Claude Code tells the agent that the text is from another session, that the user did not type it and
  that it approves nothing.
- The socket answers nothing. The token in `CLAUDE_CODE_MESSAGING_TOKEN` was not needed.
- According to the documentation, commands in the sandbox cannot reach the socket. A session that
  skips permission questions holds a message until its user allows it. The setting
  `crossSessionInbound` can refuse all of them, and a message that repeats another is dropped.

## Which session calls

- **A shell command** has the id in `CLAUDE_CODE_SESSION_ID`, like a hook.
- **An MCP server** has the same variable, but it is started once and keeps the value. After `/clear`
  that is the id of a session that has ended. A call does not say which session it is from. The parent
  process of the server is the `claude` process, as for a hook.

## Tools of an MCP server

- A user's servers are under `mcpServers` in `~/.claude.json`, or in the `.claude.json` inside the home
  that `CLAUDE_CONFIG_DIR` names (for `~/.claude` too when the variable names it, according to a text
  in the program). An entry needs a `command` and `args`.
- An agent gets the names of the tools and the server's `instructions`. It has to search for a tool
  before it can call it; one asked to call a tool first did the search and forgot the call. With
  `"anthropic/alwaysLoad": true` in its `_meta` a tool is there from the start.
- A call of 55 seconds was answered.
- The client asks for `server/discover` first, and goes on with `initialize` if there is no such
  method. Those of Codex and Antigravity do the same.

## In the sandbox

Claude Code can run shell commands in a sandbox. A command there can read the user's home, apart from
what the settings deny, and write in few places. It can lock a file that it may only read, and that
lock counts on both sides of the sandbox. It can ask with `kill(pid, 0)` whether a process exists,
also one that it may not signal. `ps` does not run there. Hooks run outside it.

## What follows for ork

- **`ork hook` never exits 2** (which would block every shell command), refusing with JSON and code 0.
  **A crash lets the command through** (a signal in release builds, code 101 in debug builds).
- **`ork hook` creates the gate's lock file** when missing, since a command in the sandbox cannot.
- **The hook before a command has a minute,** and the others 10 seconds, because macOS checks new
  programs and one hook that waited 10 seconds had its command refused.
- **A session is gone** after a non-`clear` `SessionEnd`, or when its process has ended. **Across
  `/clear` it keeps its name, model, effort and unread mail,** matched by the `claude` process.
- **Claude Code chooses the conversation title.** At `UserPromptSubmit`, if the custom title exactly
  matches the current internal Ork name, the hook replaces it with the agent's saved focus when
  available. Other titles are left alone. With `source` `compact`, the hook repeats the guide.
- **Model and effort stay** from the last event of the session itself that named them, or from such a
  row until the agent answers, and across `/clear` unless `SessionStart` names another.
- **A session whose `Stop` names a running sub-agent is still working;** a background shell command
  can be a server and does not count. **Running sub-agents** come from their events up to
  `SubagentStop`, and `Stop` of the session drops any not still `running` in `background_tasks`.
- **After a blocked prompt a session looks as if it were working,** until its next event. One that
  another `Stop` hook keeps going looks idle until its next tool call.
- **A question shows until the next event of the agent that asked,** so an allowed command still looks
  like a question until it has ended.
- **Two windows with one session count as one.** It is gone when the one with the last prompt closes.
- **One session makes another go on 8 times in ten minutes at most;** later messages wait. **At the
  ninth `Stop` in a row `ork hook` hands over nothing** and mail starts a new turn.
- **Only an idle session is woken;** a message behind a question would start the agent on `Esc`, and a
  working one gets mail from a hook.
- **An MCP server knows its session by the process** that both belong to.
- **Texts for an agent name the tools, not the commands,** because the sandbox may forbid writing
  `ork`'s files; a command that fails for that reason names the tools.

## Not tested

Two hooks that disagree, agent teams, and the desktop and web apps. The answers above were seen in
headless runs (`claude -p`), and one refusal in an interactive session.

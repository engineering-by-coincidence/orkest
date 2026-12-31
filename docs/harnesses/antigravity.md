# Antigravity

What `ork` relies on in `agy`, the command line of Antigravity. Each statement was seen in a run of
the real CLI, version 1.6.2 or 1.6.3 on macOS, unless it says otherwise. Test again before relying on
something not listed.

## Where hooks are

In `hooks.json`, as named groups. `ork` has a group of its own:

```json
{
  "ork": {
    "PreToolUse": [
      {
        "matcher": "run_command|ask_question",
        "hooks": [
          { "type": "command", "command": "exec /path/to/ork hook antigravity", "timeout": 60 }
        ]
      }
    ],
    "PreInvocation": [
      { "type": "command", "command": "exec /path/to/ork hook antigravity", "timeout": 10 }
    ],
    "Stop": [
      { "type": "command", "command": "exec /path/to/ork hook antigravity", "timeout": 10 }
    ]
  }
}
```

This is the user's own file, `~/.gemini/config/hooks.json`, which `ork setup` writes. A workspace
can have one too, `.agents/hooks.json`, and the answers below were seen with that. An open session
picks up a changed file by its next prompt. The timeout is in seconds. According to the CLI's
documentation, `"enabled": false` in a group switches it off.

The events other than `PreToolUse` and `PostToolUse` have no matcher. Their hooks stand in the list
itself, without the level of the group.

## Before a shell command

A `PreToolUse` hook runs once before each shell command, if its matcher names `run_command`. It gets
one JSON object on standard input. The fields the gate needs:

| Field                       | Holds                                    |
| --------------------------- | ---------------------------------------- |
| `hookEventName`             | `PreToolUse`.                            |
| `toolCall.name`             | `run_command`.                           |
| `toolCall.args.CommandLine` | The command line, as the agent wrote it. |

It also sends `cwd`, `conversationId`, `rootConversationId`, `workspacePaths`, `modelName`,
`lastUserInput`, `stepIdx`, `toolCall.id` and two paths.

## Answers

| The hook                             | The command  | The agent sees |
| ------------------------------------ | ------------ | -------------- |
| Exits 0 and prints nothing or `{}`   | Runs         | Nothing        |
| Exits 0 and prints a refusal (below) | Does not run | The reason     |
| Exits 0 and prints something else    | Runs         | Nothing        |
| Exits 1 or 2                         | Runs         | Nothing        |
| Is killed by a signal                | Runs         | Nothing        |
| Is still running at its `timeout`    | Runs         | Nothing        |

A refusal is `{"decision": "deny", "reason": "why, and what to run instead"}`. The agent sees the
reason after the words `tool call denied by pre-tool hook:`.

## The life of a session

Seen in interactive sessions. The documentation calls a session a conversation.

| What happens                                        | Events                                           |
| --------------------------------------------------- | ------------------------------------------------ |
| It opens or is resumed                              | None                                             |
| The first prompt of a new one                       | `SessionStart`, then `PreInvocation`             |
| Any other prompt                                    | `PreInvocation`                                  |
| Each call of the model                              | `PreInvocation`, and `PostInvocation` after it   |
| The agent is done                                   | `Stop`                                           |
| The agent asks the user a question                  | `PreToolUse` for the tool `ask_question`         |
| The user answers it, or skips it with `Esc`         | `PostToolUse`, and later `PreInvocation`         |
| The agent asks for permission                       | `PreToolUse` for the tool, before the question   |
| The user refuses it                                 | None                                             |
| The user presses `Esc`                              | None                                             |
| `/clear`, `/exit`, or its process ends or is killed | None                                             |

- Every event has `conversationId`, `cwd` and `modelName`, which has the effort at the end of its name.
  `/effort` sends none, and only changes the settings that all conversations share (1.6.7). The next
  `PreInvocation` has the new name.
- **A sub-agent has a conversation of its own** and sends its own events, from its first `PreInvocation`
  to its `Stop`, without a kind. There `rootConversationId` names the conversation of its parent. In
  all others the two are the same. Interrupting one with `Esc` sends no event.
- `fullyIdle` in `Stop` can stay `false` after a sub-agent has ended, so it says little.
- **An open conversation is locked.** While it is open, also in a headless run, the process holds a lock
  on `~/.gemini/antigravity-cli/presence/<conversationId>.lock`. After `/clear`, `/exit` or `kill -9`
  the lock is free. The documentation does not mention it.
- The parent process of a hook is the `agy` process of its session. That needs `exec` in front of the
  command: a shell runs it, and some shells stay in between.

## Telling the agent something

A hook for `PreInvocation` can add a text to what the model reads next, at the start of a turn and in
the middle of one:

```json
{ "injectSteps": [{ "systemMessage": { "systemMessage": "text" } }] }
```

After `Stop`, `{"decision": "continue", "reason": "text"}` makes the agent go on with the text. The
next `Stop` has `continuationActive` set to `true`. `terminationReason` was `NO_TOOL_CALL` when the
agent was done. The documentation lists others, for a turn that failed, reached a limit or was
cancelled by the user.

## Waking a session

`agy agentapi send-message <conversationId> <text>` sends a text to an open conversation, from
anywhere. That took 0.1 seconds.

| The session | What happens                                     |
| ----------- | ------------------------------------------------ |
| Is idle     | It starts a turn with the text.                  |
| Works       | The agent reads the text in the turn that runs.  |

- **It needs `ANTIGRAVITY_AGENTAPI_EXE`, `ANTIGRAVITY_LS_ADDRESS` and `ANTIGRAVITY_CSRF_TOKEN`** of
  the process that has the conversation open. The shell commands of the agent have all three. Hooks
  and MCP servers have none.
- The token opens the whole session to whoever has it.
- For a conversation that does not exist the command ends with code 0, too. With a wrong address or
  token it ends with code 1, and its output is JSON with an `error`.
- `PreInvocation` runs each time, so a hook can add more. Its `lastUserInput` is still the last text
  that the user typed.

## Which session calls

- **A shell command** has the id in `ANTIGRAVITY_CONVERSATION_ID`. For a sub-agent that is its own id,
  and the one of its session is in `ANTIGRAVITY_ROOT_CONVERSATION_ID`. Otherwise the two are the same.
- **An MCP server** gets no variable of Antigravity. Each `tools/call` names the conversation in
  `_meta`, as `antigravity.google/conversation_id`, and the one of its session as
  `antigravity.google/root_conversation_id`.

## Tools of an MCP server

A user's servers are under `mcpServers` in `~/.gemini/config/mcp_config.json`. One that
`agy mcp disable` has switched off has `"disabled": true` there. When the user presses `Esc` during a
call, the server gets `notifications/cancelled` with the `requestId`.

## Questions to the user

In the mode `auto` a harmless shell command ran without one. Of two commands that sent a text to
another session, one ran and the other asked first. A tool of an MCP server ran if its annotations say
that it only reads. Another one asked, and the user can allow it for good. With `mcp(NAME/*)` in
`permissions.allow` all tools of the server NAME ran without a question.

## In the sandbox

Antigravity can run an agent's commands in a sandbox, and did so in these runs. A command there:

- can change files in the workspace, in the temporary directories and in `~/.cache`;
- can read the directories of common tools, such as `~/.local/bin`;
- can read nothing else in the user's home, and for most of it `stat` fails too;
- reaches no socket and no port of another program, not even the one of its own session, so
  `agy agentapi` fails there.

A lock on a file in `~/.cache` counts on both sides of the sandbox. A command there can ask with
`kill(pid, 0)` whether a process exists, also one that it may not signal.

## What follows for ork

- **It needs its own answer.** The refusal of Claude Code and Codex counts as "something else".
- **`ork` keeps its files in `~/.cache/ork`.** In most other places in the user's home, the gate could
  not take turns here.
- **A session is gone** when its lock is free or its process has ended. The lock counts only if it was
  held when a hook looked, so that `ork` still works when a later version drops it. **`/clear` opens a
  new session,** since it sends no event and frees the old lock.
- **Running sub-agents** come from their events up to their `Stop`. Because `Esc` sends no event and
  `PreInvocation` also runs before each step of a turn, a `PreInvocation` of the session empties the
  list only when the session was not working; those still working come back on their next event.
- **After `Esc` a session looks as if it were working,** until its next event. So does one that asks for
  permission, and one whose user has refused it.
- **A session can be woken once it has run a command of `ork`.** That is where `ork` sees the
  loopback address and the token; waking runs the `agy` on `ork`'s own `PATH`. So the first prompt
  comes with the request to run one, which a small model may ignore. Texts for an agent name the
  commands here, although it has the tools as well.
- **What `ork mail read` shows counts as read.** `PreInvocation` comes before the agent could mark it.
  So the server has no tool `mail_ack` here, and a call that was cancelled takes no message.
- **A command in the sandbox wakes nobody.** It leaves that to the next hook, which runs outside of the
  sandbox. Here that is `PreInvocation`, right after the command.
- **`ork hook` prints nothing for a command that may run.** According to the CLI's documentation,
  `"decision": "allow"` also skips the question to the user.

## Background conversations

In CLI 1.6.5, print mode rejects `/rename`. The [1.6.4 release notes](https://antigravity.google/docs/changelog/)
describe how Remote Control hides new headless runs until interactive use. Older entries are unchanged.
Set `"showHeadlessSessions": false` in `~/.gemini/antigravity-cli/settings.json` to hide eligible runs
from Agent View and the local picker. Exact conversation IDs still work, including `ork run --after`.

## Not tested

Two hooks that disagree, and the Antigravity app and IDE. According to the documentation these two read
the same hooks. The answers above were seen in headless runs.

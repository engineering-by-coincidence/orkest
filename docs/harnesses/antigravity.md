# Antigravity

What `ork` relies on in `agy`, the command line of Antigravity. Each statement was seen in a run of
the real CLI, version 1.6.2 on macOS, unless it says otherwise. Test again before relying on
something not listed.

## Where hooks are

In `hooks.json`, as named groups. `ork` has a group of its own:

```json
{
  "ork": {
    "PreToolUse": [
      {
        "matcher": "run_command",
        "hooks": [
          { "type": "command", "command": "/path/to/ork hook antigravity", "timeout": 10 }
        ]
      }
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

A `PreToolUse` hook with the matcher `run_command` runs once before each shell command. It gets one
JSON object on standard input. The fields the gate needs:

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
| The user presses `Esc`                              | None                                             |
| `/clear`, `/exit`, or its process ends or is killed | None                                             |

- Every event has `conversationId`, `cwd` and `modelName`.
- **A sub-agent has a conversation of its own** and sends its own events. There `rootConversationId`
  names the conversation of its parent. In all others the two are the same.
- `fullyIdle` in `Stop` can stay `false` after a sub-agent has ended, so it says little.
- **An open conversation is locked.** While it is open, also in a headless run, the process holds a lock
  on `~/.gemini/antigravity-cli/presence/<conversationId>.lock`. After `/clear`, `/exit` or `kill -9`
  the lock is free. The documentation does not mention it.
- The parent process of a hook is the `agy` process of its session. That needs `exec` in front of the
  command: a shell runs it, and some shells stay in between.

## In the sandbox

Antigravity can run an agent's commands in a sandbox, and did so in these runs. A command there:

- can change files in the workspace, in the temporary directories and in `~/.cache`;
- can read the directories of common tools, such as `~/.local/bin`;
- can read nothing else in the user's home, and for most of it `stat` fails too.

A lock on a file in `~/.cache` counts on both sides of the sandbox. A command there can ask with
`kill(pid, 0)` whether a process exists, also one that it may not signal.

## What follows for ork

- **It needs its own answer.** The refusal of Claude Code and Codex counts as "something else".
- **`ork` keeps its files in `~/.cache/ork`.** In most other places in the user's home, the gate could
  not take turns here.
- **A session is gone** when its lock is free or its process has ended. The lock counts only if it was
  held when a hook looked, so that `ork` still works when a later version drops it.
- **After `Esc` a session looks as if it were working,** until its next event.
- **`ork hook` prints nothing for a command that may run.** According to the CLI's documentation,
  `"decision": "allow"` also skips the question to the user.

## Not tested

Two hooks that disagree, and the Antigravity app and IDE. According to the documentation these two read
the same hooks. The answers above were seen in headless runs.

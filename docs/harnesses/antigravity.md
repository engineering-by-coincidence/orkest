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
can have one too, `.agents/hooks.json`, and the answers below were seen with that. The timeout is in
seconds. According to the CLI's documentation, `"enabled": false` in a group switches it off.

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

## In the sandbox

Antigravity can run an agent's commands in a sandbox, and did so in these runs. A command there:

- can change files in the workspace, in the temporary directories and in `~/.cache`;
- can read the directories of common tools, such as `~/.local/bin`;
- can read nothing else in the user's home, and for most of it `stat` fails too.

A lock on a file in `~/.cache` counts on both sides of the sandbox.

## What follows for ork

- **It needs its own answer.** The refusal of Claude Code and Codex counts as "something else".
- **`ork` keeps its files in `~/.cache/ork`.** In most other places in the user's home, the gate could
  not take turns here.
- **`ork hook` prints nothing for a command that may run.** According to the CLI's documentation,
  `"decision": "allow"` also skips the question to the user.

## Not tested

Commands run by sub-agents, two hooks that disagree, interactive sessions, and whether an open
session picks up a changed hook. The runs above were headless.

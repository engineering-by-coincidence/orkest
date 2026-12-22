# Claude Code

What `ork` relies on in Claude Code. Each statement was seen in a run of the real CLI, version
2.1.355 on macOS, unless it says otherwise. Test again before relying on something not listed.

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

## Answers

| The hook                                 | The command   | The agent sees                       |
| ---------------------------------------- | ------------- | ------------------------------------ |
| Exits 0 and prints nothing               | Runs          | Nothing                              |
| Exits 0 and prints a refusal (below)     | Does not run  | The reason                           |
| Exits 2                                  | Does not run  | The hook's command line and stderr   |
| Exits 1 or 101                           | Runs          | Nothing                              |
| Is killed by a signal                    | Runs          | Nothing                              |
| Exits 0 and prints something else        | Runs          | Nothing                              |
| Is still running at its `timeout`        | Runs          | Nothing                              |

A refusal:

```json
{
  "hookSpecificOutput": {
    "hookEventName": "PreToolUse",
    "permissionDecision": "deny",
    "permissionDecisionReason": "why, and what to run instead"
  }
}
```

The agent sees the reason after the words `PreToolUse:Bash hook error:`, so write it as a full
sentence that makes sense there.

## In the sandbox

Claude Code can run shell commands in a sandbox. A command there can read the user's home, apart from
what the settings deny, and write in few places. It can lock a file that it may only read, and that
lock counts on both sides of the sandbox. Hooks run outside it.

## What follows for ork

- **`ork hook` never exits 2.** That is the code for a usage error everywhere else in `ork`, and
  here it would block every shell command of every session. It refuses with JSON and exit code 0.
- **A crash lets the command through.** A panic ends the release build with a signal, and a debug
  build with code 101.
- **`ork hook` creates the gate's lock file** when it is missing. A command in the sandbox cannot.
- **The hook entry sets its own short `timeout`.** A slow hook holds up the command until then. The
  test used 5 seconds; the default was not measured.

## Not tested

Commands run by sub-agents or in the background, and two hooks that disagree. Apart from one refusal
in an interactive session, the runs above were headless (`claude -p`).

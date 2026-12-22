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
Code uses. `hooks = false` under `[features]` in `config.toml` switches all of them off. They are on
without that line.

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

## In the sandbox

This was seen with `codex sandbox`, which runs one command there and asks no model, in the mode
`workspace-write`. The command could read the user's home but write in few places. It could lock a
file that it might only read, and that lock counted on both sides of the sandbox.

## What follows for ork

- One answer format serves both harnesses, and the rule that `ork hook` never exits 2 holds here too.
- The hook definition `ork setup` writes for Codex stays the same from release to release. Anything
  that varies belongs in the binary, or every update would switch the gate off until the user
  trusted it again.
- `ork setup` puts its hook where the one it replaces was, and leaves an empty group when it takes
  one out that others follow.
- `ork setup` reports a Codex hook that is installed but not trusted. It looks installed and does
  nothing. Trusting it is left to the user.

## Not tested

Whether hooks run inside the sandbox, commands run by sub-agents or in the background, two hooks that
disagree, and interactive sessions.
The runs above were headless (`codex exec`).

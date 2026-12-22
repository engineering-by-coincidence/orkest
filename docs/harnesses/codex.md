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

## Trust

Codex runs a hook only after the user has trusted it. The tests used
`--dangerously-bypass-hook-trust`, so the steps below come from the previous tool's code and
have not been tested here:

- Codex stores a hash with its trust, so a hook whose definition changes has to be trusted again.
- The user grants trust in Codex, under `/hooks`.

## What follows for ork

- One answer format serves both harnesses, and the rule that `ork hook` never exits 2 holds here too.
- The hook definition `ork setup` writes for Codex stays the same from release to release. Anything
  that varies belongs in the binary, or every update would switch the gate off until the user
  trusted it again.
- `ork setup` reports a Codex hook that is installed but not trusted. It looks installed and does
  nothing.

## Not tested

Commands run by sub-agents or in the background, two hooks that disagree, and interactive sessions.
The runs above were headless (`codex exec`).

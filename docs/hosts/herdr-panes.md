# Agents in a pane of Herdr

`ork run --pane` hands a task to an agent in an ordinary interactive session, in a pane beside the one
that asks. Its user watches it, answers it and can type to it, while the caller gets the answer.
[Herdr](herdr.md) has what `ork` relies on there.

```sh
ork run --pane --harness codex --model <model> --effort high 'Fix the parser'
ork run --after 7 'And the tests?'      # more work for the same session, and its answer
ork run steer 7 'Use tabs.'             # a hint while it works, without waiting
ork run follow 7                        # where it is, what it was told and what it said
```

The rules for `ork run` apply: policy, allowance, bought credits, and one task at a time in a worktree.

- **The command ends with the turn** and prints everything that the agent said at the end of a turn since
  the wait began, in order. When its user asks it something else before that, both answers are there.
- **The session stays open.** `--limit` (one hour unless told otherwise) ends the wait and nothing else.
  What the agent says later is in `ork run follow`, also if its session began only after the wait.
- **Two agents sit beside the caller.** Further ones go to tabs of their own, three in each. A place that
  is free again is taken first. `ork` puts the labels `herdr.space` and `herdr.tab` on the terminal, and
  Herdr shows it there without moving the focus. The pane closes when its program ends.
- **It is a session like any other,** with a name, mail and a place in `ork status`, and it is shown with its
  task until it says itself what it does. It may use
  `ork run` and `ork consult` without a pane, but it opens no further panes. Ask the one that handed
  out the task for those.
- **Its terminal has the label `ork.task`** with the number of the run, beside
  [those of its session](herdr.md#session-labels). The plugin shows both as one agent.

## What each harness does

Each one works in its automatic mode with the limits of a run without a pane. What that mode does not
allow is a question to its user. `ork` answers none of them: not whether to trust a folder, and not
whether to run a command. [Without questions](#without-questions) says how the user turns them off.

| Harness     | Started with                                                                                    | Its answer comes      | A turn that failed is known from            |
| ----------- | ----------------------------------------------------------------------------------------------- | --------------------- | ------------------------------------------- |
| Claude Code | `--permission-mode auto`, `--strict-mcp-config` with the server of `ork` alone                  | by itself             | `StopFailure`                               |
| Codex       | `--no-daemon`, `--approve-for-me`, `--disable apps`, `--disable plugins`                        | by itself             | the file of the conversation                |
| Antigravity | `--mode auto`, `--settings` that deny `mcp(*)`                                                  | as mail to the caller | `Stop` with another `terminationReason`     |
| OpenCode    | `--standalone`, `--auto`, the agent `build` and the rules of a run in its configuration         | as mail to the caller | `StopFailure` from the plugin of `ork`      |
| Kiro        | `--agent-engine v3`, `--agent vibe`, `--trust-tools` for files, search and the shell            | as mail to the caller | nothing, so the wait lasts until `--limit` |

- The hooks of the last three do not tell what the agent said. It is asked to send its report with
  `ork mail send`, and the command says that the report comes by mail.
- **Codex sends no event when a request fails.** The row `task_complete` in the file at `transcript_path`
  has an `error` then. `ork` looks there every two seconds. Without such a file, which a hook has to
  name, the wait lasts until `--limit`.
- `StopFailure` of Claude Code has the text that its user sees in `last_assistant_message`, the kind of
  error in `error`, and sometimes `error_details`.

## Without questions

An agent that waits for an answer holds up the one that waits for it. The user can let agents in a pane
go ahead with everything, for a harness, a model or an account in a directory and below it. That is an
entry in `~/.config/ork/policy.json` with `"yolo": true`:

```json
{ "~/hobby": [{ "harness": "codex", "yolo": true }] }
```

There is no option for it, because an agent that may run `ork` could give itself those rights then. The
command says when a session asks nobody. Such an agent can delete files and use the network, and
no sandbox is around its commands.

| Harness     | Started with                                                                  | What it still asks           |
| ----------- | ----------------------------------------------------------------------------- | ---------------------------- |
| Claude Code | `--permission-mode bypassPermissions`                                         | whether to trust a new folder, and the first time whether to use this mode |
| Codex       | `--dangerously-bypass-approvals-and-sandbox`                                  | nothing                      |
| Antigravity | `--dangerously-skip-permissions`, `--settings` with `trustedWorkspaces`        | nothing                      |
| Kiro        | `--trust-all-tools`, `--trust-workspace`                                      | nothing                      |
| OpenCode    | the same as otherwise                                                         | nothing. What its rules do not name is refused |

Codex 0.180.0, Antigravity 1.6.7 and Kiro did a task that way in a folder that was new to them. Nothing is
saved: without the entry, they ask about the folder again. Antigravity still shows "Auto mode" below its
prompt, but its commands ran without the sandbox of that mode.

Claude Code, Antigravity and OpenCode still do not get the MCP servers of the user. Kiro can use its own
ones then, and those that the folder brings. An organization can forbid this mode of Claude Code. Runs
without a pane do not change: nobody could answer there, so what is not allowed is refused.

## What the caller hears

One mail for each occurrence, in the name of the agent, and a line on the standard error of the command:

- The agent has not begun after 30 seconds. Its CLI may show a question, such as whether to trust the
  folder. The mail is from `ork` as long as there is no session.
- The agent has asked its user something, and that has waited for ten seconds.
- Its user has interrupted it. The wait goes on, for they may tell it something.

The command ends with 1 and the reason when

- the turn failed, whatever the agent had said before,
- the pane was closed before the turn was over,
- the time was up,
- its user cleared the conversation or opened another one in the pane. What is said there is not the
  answer, and the reason names the session that is there now,
- its session turns out to be on another account than the one that was allowed,
- it began to spend bought credits that the user has not allowed.

## More for the same session

`ork run --after` sends the text as mail, wakes the agent if it is idle, and waits for the turn that
begins with it. It finds a session that its user has resumed in another terminal of Herdr. However many
of these messages there are, none is held back as one too many.

`ork run steer` is for an agent that works or that somebody waits for. On an idle one it would begin a
turn without the checks of a run, so it is refused and names `--after`.

A run is kept as long as its session is open, also when a hundred newer ones are there.

## What is refused

Nothing has begun or was sent when one of these is refused:

- a caller outside of Herdr, in no tab, on another machine (`--on`), or in such a pane itself. A sandbox
  can keep a command from Herdr, and then it has to run outside of that
- a login by a variable such as `ANTHROPIC_API_KEY`, `CODEX_API_KEY` or, for OpenCode,
  `OPENROUTER_API_KEY`. Whoever can ask Herdr about its terminals would see the key
- a task of more than 100,000 bytes, or more than one mail holds with `--after` (6,000), or with a NUL
  character
- `--after` and `steer` when the session is closed, is on another account, or has made way for another
  one in the pane. To write to that one knowingly, use `ork mail send`
- `--after` when no terminal of Herdr shows the session, because nobody would hear the answer
- `ork consult --after` as long as the session is open. Two processes cannot share it

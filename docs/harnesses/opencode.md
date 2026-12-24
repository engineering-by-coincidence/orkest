# OpenCode

What `ork` relies on in `opencode`, the command line of OpenCode. Each statement was seen in a run
of the real CLI, version 2.6.7 on macOS, unless it says otherwise. Tests ran with
`XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME` and `XDG_CACHE_HOME` set to fresh directories,
a separate port via `opencode service set port`, interactive sessions in a private `tmux -L`
server, a local OpenAI-compatible stand-in provider in `opencode.json`, and a check against
`opencode/mimo-v2.6-flash-free`. Test again before relying on something not listed.

## Where plugins are

OpenCode 2.6.7 has no external hook command file. It loads in-process JavaScript or TypeScript
server plugins (documented at `https://opencode.ai/docs/plugins`). Any `.js` or `.ts` file,
symlink, or package directory in `$XDG_CONFIG_HOME/opencode/plugins/` (by default
`~/.config/opencode/plugins/`, or `plugin/`, or under `$OPENCODE_CONFIG_DIR`) is loaded for every
session of the user, in any directory (Git or not) and for every agent (`build`, `plan` and
sub-agents), without editing `opencode.json` or `opencode.jsonc` and without installing
`@opencode/plugin`.

A version 2 plugin exports `{ id, setup(ctx) }`. A version 1 function export (`event`,
`chat.message`, `tool.execute.before`, `shell.env`) fails with `PluginModule.LoadError: Plugin must
export a default definition with an id and an effect or setup function.` OpenCode asks for no trust
before loading a plugin. `setup(ctx)` runs once per active project directory
(`ctx.location.directory`) and may return a cleanup function. Local plugin files are watched and
reloaded on change or on `opencode reload`.

## The two sides of a plugin

A window (the TUI) is one process, and the server that runs its agent is another. A folder in
`plugins/` whose `package.json` has the exports `./server` and `./tui` was loaded on both sides, by
windows on the shared server and with `--standalone`, and without an entry in a settings file. A
plugin for the window alone can be named under `plugins` in `cli.json`, by its folder: a path to a
file and a package without the export `./tui` were not loaded, and the window said nothing.

`./tui` exports `{ id, setup(ctx) }` as well. It runs in the process of the window, and has:

- `ctx.ui.router.current()`: `{ "type": "home" }`, or `{ "type": "session", "sessionID": "ses_1" }`
  for the session on screen. It changed on `/new`, with `--session`, and at a first prompt 6 ms
  before the server ran the hook `prompt`. `opencode run` has no window, so only the server saw it.
- `ctx.data.listen(fn)`: the events of the server, such as `session.execution.started`.
- `ctx.client.session.prompt({ sessionID, text })` and `.synthetic(...)`, which start a turn.
- A function that `setup` returns. It ran on `/exit`, on `Ctrl+C` in an idle window and when the
  terminal closed (SIGHUP), each time before the process ended. On `kill -9` nothing ran.

## Hooks, events and data

On the side of the server, `setup(ctx)` registers async callbacks and may read
`ctx.event.subscribe()`:

```js
export default {
  id: "ork",
  async setup(ctx) {
    await ctx.tool.hook("execute.before", async (ev) => { /* ... */ });
  },
};
```

Shortened payloads seen in runs (`ctx.location.directory` was `"/work/app"`):

- `ctx.session.hook("prompt")`:
  `{ "sessionID": "ses_1", "messageID": "msg_1", "prompt": { "text": "hi", "files": [] } }`
- `ctx.session.hook("context")` (and `"compaction"`):
  `{ "sessionID": "ses_1", "agent": "build", "model": { "id": "m", "providerID": "p",`
  `"variant": "high" }, "system": [{ "type": "text", "text": "..." }], "messages": [...] }`
- `ctx.session.hook("experimental.step")`:
  `{ "sessionID": "ses_1", "first": true, "messages": [] }`
- `ctx.session.hook("experimental.idle")`: `{ "sessionID": "ses_1", "background": [] }`
- `ctx.tool.hook("execute.before")`:
  `{ "tool": "shell", "codemode": false, "sessionID": "ses_1", "agent": "build",`
  `"messageID": "msg_1", "id": "call_1", "input": { "command": "cargo test" } }`
- `ctx.tool.hook("execute.after")`: the same plus `"status": "completed"` and `"result"` (or
  `"status": "error"` and `"error"`).
- `ctx.shell.hook("create.before")`:
  `{ "command": "echo hi", "cwd": "/work/app", "timeout": 120000, "shell": "/bin/zsh", "env": {} }`
- `ctx.permission.hook("evaluate")`:
  `{ "sessionID": "ses_1", "agent": "build", "action": "shell", "resources": ["echo hi"],`
  `"effect": "allow", "source": { "type": "tool", "messageID": "msg_1", "id": "call_1" } }`
- `ctx.event.subscribe()`: bus objects `{ "id": "evt_1", "type": "session.execution.started",`
  `"location": { "directory": "/work/app" }, "data": { "sessionID": "ses_1" } }`.

What can be had: `sessionID` is on every hook above except `shell.create.before`; working directory
is `ctx.location.directory` (and `ev.cwd` on `shell.create.before`); model and effort are
`ev.model` (`providerID`, `id`, and `variant` for `#effort`, omitted or `"default"` when unset) on
`context`, `experimental.model.resolve` and `session.step.started`; tool name and command are
`ev.tool` (`"shell"`, also with `codemode: true` when called through Code Mode `execute` as
`tools.shell(...)`) and `ev.input.command`; sub-agents run as child sessions (`agent` e.g.
`"general"`), where `await ctx.session.get({ sessionID })` returns `parentID: "ses_parent"`.

## Answers, refusals and failures

- **At a prompt:** in `prompt`, `ctx.session.synthetic({ sessionID, text, resume: false })` put a
  message before the prompt. The model read it, it stayed in the conversation, and the window did
  not draw it. Text added to `ev.prompt.text` was drawn as typed by the user. In `context`, pushing
  `{ type: "text", text }` to `ev.system` counts for one request only.
- **After a tool:** in `tool.execute.after` with `status === "completed"`, pushing
  `{ type: "text", text }` to `ev.result.content` adds text to the tool output the model reads.
- **Refuse a shell command:** throwing `new Error("why")` in `tool.execute.before` (or
  `shell.create.before`) stops direct `shell` calls and Code Mode `tools.shell(...)`; the model
  reads `{"error":{"type":"unknown","message":"why"},"content":[]}` and continues its turn.
- **Keep going at the end of a turn:** calling `await ctx.session.prompt({ sessionID, text })` in
  `experimental.idle` starts the next turn before the session goes idle.

Hooks have **no timeout**: a 4-second sleep in `tool.execute.before` delayed the command by 4.2
seconds and let it run, so a hung hook stalls that step. A missing plugin directory in
`opencode.json`, a bad export, or a throw in `setup` logs `WARN` (`failed to load plugin`) in
`$XDG_DATA_HOME/opencode/log/opencode.log` while other plugins run. Throwing in `prompt` aborts the
prompt (`HTTP 500`); throwing in `tool.execute.before` fails only that tool call.

## The life of a session

Seen in interactive TUI sessions in `tmux`, and one free-limit error in `opencode run`.

| What happens                           | Events and hooks                                       |
| -------------------------------------- | ------------------------------------------------------ |
| TUI opens, or resumes (`--session`)    | `setup(ctx)` for the directory; no session event       |
| `/clear` / `/new` in the TUI           | None (`/new` creates a session on the next prompt)     |
| First prompt of a new session          | `session.created`, `prompt`, `session.execution.*`     |
| A later prompt, or prompt after resume | `prompt`, `experimental.step`, `context`, `step.*`     |
| Around a tool                          | `session.tool.called`, `execute.before` / `.after`     |
| Asking permission (e.g. reading `.env`)| `permission.asked`                                     |
| Allowing it, or refusing with `Esc`    | `permission.replied` (`once`, `always` or `reject`)    |
| Turn ends                              | `experimental.idle`, `session.execution.succeeded`     |
| Upstream HTTP 500 / free-tier limit    | `session.retry.scheduled` / `error` (`free-limit`)     |
| Single `Esc` / double `Esc` in a turn  | None / `session.step.failed`, `.execution.interrupted` |
| `Ctrl+C` during a turn                 | TUI exits with no event; shared server finishes turn   |
| `/exit`, `SIGHUP`, `kill -9` on TUI    | None; any turn on the shared server finishes alone     |
| A sub-agent runs                       | Child `session.created`, own events, inbox result      |
| `/compact`                             | `compaction`, `session.compaction.started` / `.ended`  |

- On `First prompt`, `session.inbox.enqueued`, `experimental.step`, `session.execution.started`,
  `session.inbox.delivered`, `title`, `context` and `session.step.started` run before streaming;
  an open TUI also emits `session.viewed` after `session.execution.succeeded`.
- **The server does not know which windows are open.** It is shared (`opencode serve --service`) and
  outlives them: `GET /api/session/<id>` is the same after `/exit` or `kill -9`, and no session has
  a lock. Only the side of the window knows. With `--standalone` the server ends with the window.

## Waking a session

- **From inside the window.** A plugin that watched a file called `ctx.client.session.prompt` for
  the session on screen, and the idle session started a turn, also with `--standalone`. `synthetic`
  did the same with the shared server, and its text was not drawn as something the user had typed.
- **From outside,** for the shared server only: `$XDG_STATE_HOME/opencode/service.json` (mode
  `0600`, `{ id, version, url, pid, password }`, gone after `opencode service stop`) says where to
  post `{"text": "..."}`: `<url>/api/session/<sessionID>/prompt`, with HTTP Basic auth as
  `opencode`. `opencode api session.prompt --param sessionID=<id> --data '{"text":"..."}'` does the
  same. A session without a window runs the turn too, unseen.
- While the session works, the text queues (`session.inbox.enqueued`) and runs after the current
  step (`"resume": false` queues without starting a turn).
- Missing auth returns `401`; an unknown `ses_...` id returns `404` (`SessionNotFoundError`).

## Commands of the agent

OpenCode runs `shell` commands without a sandbox, via `opencode-pty` under
`$XDG_CACHE_HOME/opencode/bin/`. A command read and listed `~`, wrote `/tmp`, created and `flock`-
locked a file in `~/.cache` (with `stat` on `~/.cache/ork`, lock enforced across processes), ran
`ps` and `kill(ppid, 0)`, and reached loopback TCP. It gets `OPENCODE=1`, `AI_AGENT=opencode`,
`AGENT=1`, `OPENCODE_TERMINAL=1` and `OPENCODE_SESSION_ID=<sessionID>` (the child id in sub-agents).

## Tools of an MCP server

Global servers live in `$XDG_CONFIG_HOME/opencode/opencode.json` (or `opencode.jsonc`) under
`mcp.servers.<name>` (`type: "local"`, `command: [...]`, optional `environment` and
`"disabled": true`; `opencode mcp add --global` edits this key; documented at
`https://opencode.ai/docs/mcp-servers`). The server starts it per project directory without
`OPENCODE_PASSWORD`, `OPENCODE_SERVER_PASSWORD` or `OPENCODE_SESSION_ID`, probes `server/discover`,
then sends `initialize` (`2025-11-25`) and `tools/list`.

The model calls MCP tools inside Code Mode `execute` as `tools["ork"].<tool>(args)`. Each
`tools/call` carries `_meta["ai.opencode/sessionID"]` (child id for a sub-agent), and
`tool.execute.before` sees `codemode: true` and `tool: "ork_<tool>"`. Default `build` permissions
allow `*` (asking only on `read` of `*.env` and `*.env.*`), so read-only and write MCP tools both
ran in the TUI without asking unless `permission` sets `"mcp__ork__*": "ask"`.

## Whose account

Logins and credentials live in `$XDG_DATA_HOME/opencode/opencode.db` (`~/.local/share/opencode` by
default; [quota.md](quota.md) also notes `auth.json` for OpenRouter keys). A second home on one
machine needs its own `XDG_CONFIG_HOME`, `XDG_STATE_HOME` and service port, because the managed
service defaults to `127.0.0.1:49374`. Provider keys in the environment (tested with
`OPENROUTER_API_KEY`) apply automatically. `opencode auth list` prints active integrations,
variable names and sources (`environment` or stored) without reading secrets (`auth export` prints
secrets). Unless `OPENCODE_DISABLE_CLAUDE_CODE=1` is set, OpenCode also reads `~/.claude/CLAUDE.md`.

## What follows for ork

- **Setup** writes one folder, `~/.config/opencode/plugins/ork`, with both sides, and no settings
  file. There is no trust step. An agent calls `ork` in its shell, so it gets no MCP server.
- **Presence comes from the window.** Its plugin reports its pid, the session on screen, each change
  of it, and the end. A window killed with `kill -9` is found by its pid. A session is open while a
  window shows it. Before the first prompt a window has no session, so it is not listed.
- **Working and idle** come from `session.execution.*`, model and effort from `context`. A sub-agent
  has a `parentID` in what `ctx.session.get({ sessionID })` returns on the server.
- **The refusal** is `throw new Error(reason)` in `tool.execute.before` for `tool === "shell"`,
  which covers Code Mode as well.
- **What the agent is told** goes into the conversation with `ctx.session.synthetic`.
- **Waking** is a `synthetic` message from the plugin in the window, so it needs no password and
  never starts a turn that nobody sees.
- **A hook has no timeout,** so the plugin gives every call of `ork` one of its own and catches what
  fails. Otherwise a slow or broken `ork` would stop the agent.
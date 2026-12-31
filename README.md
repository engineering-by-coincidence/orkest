# orkest

`ork` coordinates coding agents from several vendors on one codebase. This repository is a
ground-up rewrite as a single Rust binary. It does seven jobs, for Claude Code, Codex, Antigravity,
OpenCode and Kiro:

- **The gate.** `ork gate -- <command>` coordinates heavy work across harnesses. Each harness can
  run [independent jobs](docs/scope.md#sharing-the-gate) together in separate checkouts.
  Use [`--benchmark` for timings, `--exclusive` for shared services and `--pause` before reboot](docs/quiet.md).
  [`ork gate --stats`](docs/gate-stats.md) compares wait times, overlap and failures across weeks.
  A hook refuses a heavy command that an agent starts outside the gate, including a whole run of
  Vitest, Jest, Mocha, Playwright, pytest, unittest, `cargo test` or `tsc`, ESLint on more than single
  files, a production build, or a package script named after one of these. Other build tools can take
  their turn, but nobody makes them.
- **Presence.** `ork status` lists the open sessions: which harness, model and effort, in which
  worktree, whether they work, wait or ask their user something, how many sub-agents work for them, and
  what they are doing. Hooks report all but the last, which an agent sets with `ork focus '...'`. A
  session that starts in a worktree where others are open is told so. It keeps its name after `/clear`
  in Claude Code, Codex, OpenCode (there after `/new` too) and Kiro, while Antigravity opens a new
  session. The name is for mail and Herdr. The conversation title can describe the work.
- **Mail.** `ork mail send <name> '...'` (or `--to <id>`) sends a message to another session, whatever
  its harness, and `ork mail send project '...'` to every other one in the project. A host application
  outside of any session can send one to a session too, on behalf of the user. Hooks hand it over while
  the other agent works. An idle session is woken, the sender is told what came of it, and an open
  sender hears when a recipient ends without having read its direct message.
- **Delegation.** `ork run --harness codex --model <model> '...'` hands a task to another model, which
  works in this directory by itself. `ork consult` does the same with a question: there the model can
  read, but change nothing, and only `ork consult --web` lets it look things up on the web — except on
  Antigravity, which cannot switch its search off, and `ork` says so. Both go through Claude Code,
  Codex, Antigravity, OpenCode or Kiro, say on whose account, and print the answer.
  Start the task or question with a short topic safe to display in history. Ork uses the first
  nonblank line, up to 100 characters, as the heading of a new worker conversation.
  With `--after <number>` they go on with a conversation.
  `ork run follow <number> --view` [shows what a model does](docs/worker-activity.md), `ork run steer
  <number> '...'` tells it something meanwhile, and `ork models` lists the exact names of the models.
- **Quota.** `ork quota` shows what is left of each account, when it resets, and whether it lasts until
  then: Claude Code in every home, Codex, Antigravity and Kiro, and the balance at OpenRouter if there is
  a key for it. It asks again when a number is more than three minutes old, or ten for Antigravity.
- **Files for a worktree.** A session or a worker that starts in a linked worktree of Git gets the ignored
  files that it needs from the main one, such as `.env`. [More about it below](#files-for-a-worktree).
- **Herdr.** In a terminal of Herdr, `ork` labels its terminals with what a session or a worker is
  doing. `ork run --pane` opens [an agent in a pane of its own](docs/hosts/herdr-panes.md) there.

`--help` after any command lists its options, `--json` prints a report as JSON, `--on <host>` runs a
command on [another machine](#use-another-machine), and a `-` at the end of a text reads the rest from
standard input.

Agents in Claude Code, Codex and Antigravity also get presence and mail as tools of an MCP server,
`ork`. These work where a sandbox stops the commands; OpenCode and Kiro use the commands.
Hooks and the server tell each session what `ork` is for at its first prompt — and after compaction in
Claude Code, Codex and OpenCode, while Antigravity and Kiro have no hook that reaches the agent then —
so nothing has to be added to project instruction files.

- **Herdr plugin.** [adapters/herdr](adapters/herdr/README.md) installs the `ork` panel, pane header,
  tab bar and layout into Herdr Desktop without touching your settings or modified files.

## Install

[Download Orkest for macOS or Linux](docs/downloads.md) with the Herdr plugin and a prebuilt `ork`.

To build from source, put `~/.local/bin` on `PATH` and install git and the Rust version in `rust-toolchain.toml`.

```sh
git clone https://github.com/engineering-by-coincidence/orkest && cd orkest
cargo xtask install --check    # say what would change, and change nothing
cargo xtask install            # build ork, install it and set up the machine
```

To update, run `git pull && cargo xtask install`.

`cargo xtask install` builds `ork`, installs it at `~/.local/bin/ork`, runs `ork setup`, updates the
Herdr Desktop plugin when `~/.config/herdr-app` is present, and installs the desktop quota display when
`--desktop` is passed or one was already installed. To remove `ork`, run `ork setup --remove`, pass
`--remove` to any installed adapter's `install.sh`, and delete `~/.local/bin/ork`.

`ork setup` covers `~/.claude` and every `~/.claude-*` that Claude Code has used, `~/.codex`,
`~/.gemini/config`, `~/.config/opencode` (`$XDG_CONFIG_HOME/opencode` or `$OPENCODE_CONFIG_DIR`) and
`~/.kiro` (`$KIRO_HOME`). When `CLAUDE_CONFIG_DIR` or `CODEX_HOME` is set to a home elsewhere, each of
them covers that one as well.

Five things are yours to do, because they are decisions about trust:

- In Codex, trust the hooks under `/hooks`. Codex ignores them until then.
- Let agents use the gate without asking you. In Claude Code, allow `Bash(ork gate:*)` under
  `/permissions`. The gate runs nothing but tests, builds, checks and scripts that are named after
  one of these or told to test or build, so this allows what a project's own tests can do.
- Let them use the tools as well, with `mcp__ork` under `/permissions` in Claude Code. In Antigravity,
  allow `mcp(ork/*)`. Codex does not ask. The tools list the open sessions, set a caption and pass on
  mail, nothing else.
- In Kiro, let the agent keep `ork mail wait` in the background, with an allow rule when it first asks.
  Without that job no message can wake the session.
- Let them hand work to other models. What such a model reads goes to its vendor, and counts on the
  account that `ork` names. It asks nobody: its CLI refuses what looks harmful, but OpenCode has no
  sandbox to stop the rest, and that of Kiro covers only its commands. The commands of `ork` have to run
  outside of the sandbox of the one who calls them, because the other CLI needs its own files and the
  network. In Claude Code, add `ork consult *` and
  `ork run *` to `sandbox.excludedCommands` and allow `Bash(ork consult *)` and `Bash(ork run *)`. In
  Codex, put `prefix_rule(pattern = ["ork", ["consult", "run"]], decision = "allow")` into a file under
  `~/.codex/rules`. In Antigravity, allow `command(ork consult)` and `command(ork run)`.

Existing sessions appear at the next prompt. Codex and MCP tools need a new session after setup.
After an upgrade, `ork setup --check` can flag MCP servers to reconnect when idle.

Commands in a sandbox take turns too. If they may not write to `~/.cache/ork`, those who wait see no
name, and no log is kept. To change that, add it to `sandbox.filesystem.allowWrite` in Claude Code's
`settings.json`, or to `writable_roots` under `[sandbox_workspace_write]` in Codex's `config.toml`.

- **Desktop quota.** The optional [macOS menu bar app](adapters/macos/README.md) and
  [Plasma 6 widget](adapters/plasma/README.md) show `ork quota` on the desktop; `ork setup` does
  not install them.

## Files for a worktree

Check `git status` and `ork status` before editing. For independent work alongside another writer or
unrelated local changes, use a separate Git worktree and pass its path to `ork run --in`. Coordinate
changes to the same files by mail. See [parallel work and review](docs/parallel-work.md).

A registered linked Git worktree lacks what Git ignores. When a session starts in one — at `SessionStart`
in Claude Code and OpenCode, or at the first prompt in Codex, Antigravity and Kiro — and before `ork run`
starts a worker there, `ork` copies from the main worktree every regular file that Git leaves untracked
and ignores in both worktrees and that is either:

- in the root of the main worktree with a name that begins with `.env`; or
- matched by `.worktreeinclude` in the root of the main worktree (`.gitignore` syntax, with `!` for
  exceptions).

Existing files and links are never overwritten, copies are staged in the worktree's own Git directory
with mode `0600` (new directories `0700`) and renamed into place — skipped if that is on another file
system — and the agent's environment is untouched. At most 200 files and 50 MB are copied, with
`.env` files first if there is more; without an answer from Git nothing is copied, and the agent is
told why files were left out. When files are copied, the agent is told their names once.
`ork consult` copies nothing.

## Limit what may be used where

`ork run` and `ork consult` use whatever they are asked for. To limit that in a directory and below it,
list in `~/.config/ork/policy.json` what may be used there:

```json
{
  "~/work": [
    { "harness": "claude-code" },
    { "harness": "codex", "model": "gpt-*", "credits": true, "yolo": true }
  ],
  "~/hobby": [{ "harness": "claude-code", "account": "~/.claude-private" }]
}
```

The closest directory counts. A worktree has to obey what its repository says as well. An account is what
`ork run` calls it: the home with the login, or the name of the variable with a key. For OpenCode and
Kiro, `ork` always names the home of the login, also when a key in the environment pays, so a policy
cannot tell the two apart there. `"credits": true` lets a Codex run spend bought credits once the
account's allowance is used up; without it, such a run is refused at the start and stopped once its
session log shows spending, after the first request. `"yolo": true` lets agents in a pane work
[without asking](docs/hosts/herdr-panes.md#without-questions). A mistake in this file stops both commands.

## Use another machine

`ork --on <host> ...` runs a command with the `ork` of another machine, through your own `ssh`:
`status`, `quota`, `models`, `consult`, `run` with `follow` and `steer`, and `mail send`. Name the
hosts that it may reach in `~/.config/ork/policy.json`, beside the directories and by the names that
`ssh` knows, and where a folder of this machine is on each:

```json
{ "hosts": { "builder": { "~/projects": "/data/code" }, "laptop": {} } }
```

An agent that may run `ork` reaches these hosts even where a rule keeps it from `ssh`. A host that
agents must not reach does not belong in the file.

- **What the other machine needs.** The same version of `ork`, and the CLIs of the harnesses on the
  `PATH` of a login shell. `ssh` has to get there without a question.
- **Sandboxes.** They keep `ssh` from its keys and the network, so these commands have to run outside
  of one, like `ork run`. In Claude Code, that takes `ork --on *` in the same two places.
- **Where a model works.** In the checkout there: from `~/projects/site`, that is `/data/code/site` on
  `builder`, and on `laptop`, for which the file names no folder, the same place below the home.
  `--in` names another one. It sees only what has been pushed and pulled.
- **A run goes on there** when the connection breaks or you stop the command here, until it is done or
  its `--limit` is over. `ork --on builder status` shows it, and `ork --on builder run follow 3` its
  answer.
- **Mail.** `ork mail send <name>@builder '...'` writes to a session there; the MCP tools stay on this
  machine. To answer, that machine needs a way back: `ssh` to this one by its host name, and that name
  in its own `policy.json`. The sender does not hear of it when a session there ends without having
  read a message.

## Develop

```sh
cargo xtask check        # format, lint and structure
cargo xtask test         # every test
cargo run -p ork -- paths
```

[AGENTS.md](AGENTS.md) has the layout and the rules every change follows.
[docs/scope.md](docs/scope.md) says what `ork` does and what it leaves out.

## Licence

[MIT](LICENSE). A few files of the Herdr plugin derive from Herdr's own and are under
[Apache-2.0](adapters/herdr/LICENSE-APACHE); [its README](adapters/herdr/README.md#attribution) names them.

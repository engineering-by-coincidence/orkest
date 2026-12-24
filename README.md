# orkest

`ork` coordinates coding agents from several vendors on one codebase. This repository is a
ground-up rewrite as a single Rust binary. It does seven jobs, for Claude Code, Codex and Antigravity:

- **The gate.** `ork2 gate -- <command>` runs heavy commands such as full test suites and builds one at
  a time across the machine. A hook refuses one that an agent starts outside the gate: a whole run of
  Vitest, Jest, Mocha, Playwright, pytest, unittest, `cargo test` or `tsc`, ESLint on more than single
  files, a production build, or a package script named after one of these. Other build tools can take
  their turn, but nobody makes them.
- **Presence.** `ork2 status` lists the open sessions: which harness, model and effort, in which
  worktree, whether they work, wait or ask their user something, how many sub-agents work for them, and
  what they are doing. Hooks report all but the last, which an agent sets with `ork2 focus '...'`. A
  session that starts in a worktree where others are open is told so. It keeps its name after `/clear`
  in Claude Code and Codex, while Antigravity opens a new session; in Claude Code the name is also the
  title of the session.
- **Mail.** `ork2 mail send <name> '...'` (or `--to <id>`) sends a message to another session, whatever
  its harness, and `ork2 mail send project '...'` to every other one in the project. A host application
  outside of any session can send one to a session too, on behalf of the user. Hooks hand it over while
  the other agent works. An idle session is woken, the sender is told what came of it, and an open
  sender hears when a recipient ends without having read its direct message.
- **Delegation.** `ork2 run --harness codex --model <model> '...'` hands a task to another model, which
  works in this directory by itself. `ork2 consult` does the same with a question: there the model can
  read, but change nothing, and only `ork2 consult --web` lets it look things up on the web — except on
  Antigravity, which cannot switch its search off, and `ork2` says so. Both go through Claude Code,
  Codex, Antigravity, OpenCode or Kiro, say on whose account, and print the answer.
  With `--after <number>` they go on with a conversation.
  `ork2 run follow <number>` shows what a model does, and `ork2 run steer <number> '...'` tells it
  something meanwhile. `ork2 models` lists the exact names of the models that they offer.
- **Quota.** `ork2 quota` shows what is left of each account, when it resets, and whether it lasts until
  then: Claude Code in every home, Codex, Antigravity and Kiro, and the balance at OpenRouter if there is
  a key for it. It asks again when a number is more than three minutes old, or ten for Antigravity.
- **Files for a worktree.** A session or a worker that starts in a linked worktree of Git gets the ignored
  files that it needs from the main one, such as `.env`. [More about it below](#files-for-a-worktree).
- **Herdr.** In a terminal of Herdr, `ork2` labels its terminals with what a session or a worker is
  doing.

`--help` after any command lists its options, `--json` prints a report as JSON, and a `-` at the end of a
text reads the rest from standard input.

Agents also get presence and mail as tools of an MCP server, `ork`. These work where a sandbox stops the
commands. Hooks and the server tell each session what `ork2` is for at its first prompt — and after
compaction in Claude Code and Codex, while Antigravity has no such event — so nothing has to be added to
project instruction files.

- **Herdr plugin.** [adapters/herdr](adapters/herdr/README.md) installs the `ork` panel, pane header,
  tab bar and layout into Herdr Desktop without touching your settings or modified files.

## Install

Needs git and the Rust toolchain named in `rust-toolchain.toml`. `~/.local/bin` stands for any
directory on your `PATH`.

```sh
cargo build --release --package ork
install -m 755 target/release/ork ~/.local/bin/ork2
ork2 setup            # install the hooks and the MCP server in every harness it finds
ork2 setup --check    # say whether every part is there and works
ork2 setup --remove   # take them out again
```

The `setup` commands cover `~/.claude` and every `~/.claude-*` that Claude Code has used, `~/.codex` and
`~/.gemini/config`. When `CLAUDE_CONFIG_DIR` or `CODEX_HOME` is set to a home elsewhere, each of them
covers that one as well.

The name is `ork2` until this replaces the previous `ork`. `ork2 setup` takes out what that tool had for
the same jobs: its gate, its mailbox hooks and its server `peer-mailbox`.

Four things are yours to do, because they are decisions about trust:

- In Codex, trust the hooks under `/hooks`. Codex ignores them until then.
- Let agents use the gate without asking you. In Claude Code, allow `Bash(ork2 gate:*)` under
  `/permissions`. The gate runs nothing but tests, builds, checks and scripts that are named after
  one of these or told to test or build, so this allows what a project's own tests can do.
- Let them use the tools as well, with `mcp__ork` under `/permissions` in Claude Code. In Antigravity,
  allow `mcp(ork/*)`. Codex does not ask. The tools list the open sessions, set a caption and pass on
  mail, nothing else.
- Let them hand work to other models. What such a model reads goes to its vendor, and counts on the
  account that `ork2` names. It asks nobody: its CLI refuses what looks harmful, but OpenCode has no
  sandbox to stop the rest, and that of Kiro covers only its commands. The commands of `ork2` have to run
  outside of the sandbox of the one who calls them, because the other CLI needs its own files and the
  network. In Claude Code, add `ork2 consult *` and
  `ork2 run *` to `sandbox.excludedCommands` and allow `Bash(ork2 consult *)` and `Bash(ork2 run *)`. In
  Codex, put `prefix_rule(pattern = ["ork2", ["consult", "run"]], decision = "allow")` into a file under
  `~/.codex/rules`. In Antigravity, allow `command(ork2 consult)` and `command(ork2 run)`.

A session that is already open is listed from its next prompt on. In Codex, only one that starts after
the setup is. The tools are there in a session that starts after the setup.

Commands in a sandbox take turns too. If they may not write to `~/.cache/ork`, those who wait see no
name, and no log is kept. To change that, add it to `sandbox.filesystem.allowWrite` in Claude Code's
`settings.json`, or to `writable_roots` under `[sandbox_workspace_write]` in Codex's `config.toml`.

- **Desktop quota.** The optional [macOS menu bar app](adapters/macos/README.md) and
  [Plasma 6 widget](adapters/plasma/README.md) show `ork2 quota` on the desktop; `ork2 setup` does
  not install them.

## Files for a worktree

A linked Git worktree lacks what Git ignores. When a session starts in one — at `SessionStart` in Claude
Code, or at the first prompt in Codex and Antigravity — and before `ork2 run` starts a worker there,
`ork2` copies from the main worktree:

- every regular file in the root of the main worktree whose name begins with `.env` and that Git ignores;
- every other regular file that Git ignores and that `.worktreeinclude` in the root of the main worktree
  matches. `.worktreeinclude` uses `.gitignore` syntax, with `!` for exceptions.

Existing files and links are never overwritten, copies get mode `0600` (new directories `0700`), and the
agent's environment is untouched. At most 200 files and 50 MB are copied; if there is more or Git fails,
the `.env` files are still copied and the agent is told why the rest was left out. When files are copied,
the agent is told their names once. `ork2 consult` copies nothing.

## Limit what may be used where

`ork2 run` and `ork2 consult` use whatever they are asked for. To limit that in a directory and below it,
list in `~/.config/ork/policy.json` what may be used there:

```json
{
  "~/work": [
    { "harness": "claude-code" },
    { "harness": "codex", "model": "gpt-*", "credits": true }
  ],
  "~/hobby": [{ "harness": "claude-code", "account": "~/.claude-private" }]
}
```

The closest directory counts. A worktree has to obey what its repository says as well. An account is what
`ork2 run` calls it: the home with the login, or the name of the variable with a key. For OpenCode and
Kiro, `ork2` always names the home of the login, also when a key in the environment pays, so a policy
cannot tell the two apart there. `"credits": true` lets a Codex run spend bought credits once the
account's allowance is used up; without it, such a run is refused at the start and stopped if it reaches
them while it works. A mistake in this file, such as a directory that does not exist, stops both commands
everywhere.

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

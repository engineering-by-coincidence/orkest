# orkest

`ork` coordinates coding agents from several vendors on one codebase. This repository is a
ground-up rewrite as a single Rust binary. So far it does one job, the gate: heavy commands such as
full test suites and builds run one at a time across the machine, and a hook in Claude Code, Codex
and Antigravity refuses one that an agent starts outside it.

## Install

Needs git and the Rust toolchain named in `rust-toolchain.toml`. `~/.local/bin` stands for any
directory on your `PATH`.

```sh
cargo build --release --package ork
install -m 755 target/release/ork ~/.local/bin/ork2
ork2 setup            # install the hook in every harness it finds
ork2 setup --check    # say whether every hook is there and runs
ork2 setup --remove   # take it out again
```

The name is `ork2` until this replaces the previous `ork`. `ork2 setup` takes that tool's gate out.

Two things are yours to do, because they are decisions about trust:

- In Codex, trust the hook under `/hooks`. Codex ignores it until then.
- Let agents use the gate without asking you. In Claude Code, allow `Bash(ork2 gate:*)` under
  `/permissions`. The gate runs nothing but tests, builds, checks and scripts named after one of
  these, so this allows what a project's own tests can do.

Commands in a sandbox take turns too. If they may not write to `~/.cache/ork`, those who wait see no
name, and no log is kept. To change that, add it to `sandbox.filesystem.allowWrite` in Claude Code's
`settings.json`, or to `writable_roots` under `[sandbox_workspace_write]` in Codex's `config.toml`.

## Develop

```sh
cargo xtask check        # format, lint and structure
cargo xtask test         # every test
cargo run -p ork -- paths
```

[AGENTS.md](AGENTS.md) has the layout and the rules every change follows.
[docs/scope.md](docs/scope.md) says what `ork` does and what it leaves out.

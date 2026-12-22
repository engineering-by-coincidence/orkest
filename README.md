# orkest

`ork` coordinates coding agents from several vendors on one codebase. This repository is a
ground-up rewrite as a single Rust binary. It has one command so far, `ork paths`; the gate,
the test harness and the git hooks around it are in place.

## Develop

Needs git and the Rust toolchain named in `rust-toolchain.toml`.

```sh
cargo xtask check        # format, lint and structure
cargo xtask test         # every test
cargo run -p ork -- paths
```

[AGENTS.md](AGENTS.md) has the layout and the rules every change follows.
[docs/scope.md](docs/scope.md) says what `ork` does and what it leaves out.

# orkest

`ork` coordinates coding agents from several vendors on one codebase. This repository is a
ground-up rewrite as a single Rust binary. So far it has `ork gate`, which runs one
heavy command at a time across the machine, `ork hook`, which refuses a heavy command started
outside the gate, and `ork paths`. Nothing installs the hook yet.

## Develop

Needs git and the Rust toolchain named in `rust-toolchain.toml`.

```sh
cargo xtask check        # format, lint and structure
cargo xtask test         # every test
cargo run -p ork -- paths
```

[AGENTS.md](AGENTS.md) has the layout and the rules every change follows.
[docs/scope.md](docs/scope.md) says what `ork` does and what it leaves out.

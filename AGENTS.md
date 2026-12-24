# Working in this repository

`ork` coordinates coding agents from several vendors on one codebase. It is one Rust binary.
These rules apply to every change, whoever or whatever writes it.

## Commands

```sh
cargo xtask check          # format, lint and structure; the pre-commit hook runs this
cargo xtask check --full   # the same plus the dependency audit (needs cargo-deny)
cargo xtask test           # every test, two at a time; the pre-push hook runs this
cargo xtask bless          # accept changed snapshots, after reading the diff
cargo xtask fix            # apply formatting and lint fixes
cargo xtask install        # build ork, install it into ~/.local/bin and set up the machine
```

`check`, `test` and `cargo xtask setup` point git at `.githooks`.

## Layout

| Path           | Holds                                                                                    |
| -------------- | ---------------------------------------------------------------------------------------- |
| `crates/ork`   | The binary: arguments, one module per command, output. No logic of its own.              |
| `crates/ork-*` | Libraries, one concern each. They never read the environment and never print.            |
| `crates/xtask` | The gate, the test runner, the installer and the git hooks. Standard library only. Never shipped. |
| `adapters/`    | Files a host application loads in its own language. The only place for non-Rust code.    |
| `docs/`        | Reference a reader needs. No plans and no status reports.                                |

A new top-level entry must be added to the allowlist in `crates/xtask/src/structure.rs`.

## What the gate enforces

- **Format and lints.** `rustfmt`, and clippy with the lint table in the root `Cargo.toml`. No
  `unsafe`. No `unwrap`, `expect`, `panic!` or indexing outside tests. A function has at most 80
  lines.
- **Suppressions give their reason.** Write `#[expect(lint, reason = "...")]`, never `#[allow]`.
- **One place reads the environment and one place prints.** In the binary those are
  `environment.rs` and `output.rs`. Everything else takes values and returns reports, so it can be
  tested without globals.
- **Size.** A source file has at most 500 lines and a Markdown file 200. Shipped Rust has at most
  20,000 lines in total, `adapters/` 30,000 (with source lines of at most 140 characters), and the
  binary has at most 12 top-level commands.
- **One language.** Python, JavaScript, shell and similar files fail the gate outside `adapters/`.
- **Commit subjects** have the form `type: description` or `type(scope): description`.
- **`main` moves only through pull requests.** The pre-push hook refuses a direct push.

The limits are constants in `crates/xtask/src/structure.rs` and `crates/ork/src/cli.rs`. Raising
one is a commit of its own that says why.

## What it cannot enforce

- **Tests exercise behaviour.** A feature lands with tests in `crates/ork/tests/cli` that run the
  built binary in a `Sandbox`: an empty environment, a private home and an empty `PATH`. A test
  never starts a real agent CLI and never touches the real home. Unit tests beside the code are for
  pure functions.
- **One owner for each kind of state.** Everything `ork` stores lives under the home that
  `ork-home` resolves, and only one crate opens each store. Other code asks that crate.
- **No compatibility code.** There is no earlier version to migrate from. Do not add fallbacks,
  aliases or format converters for one. The one exception is `crates/xtask/src/previous`, which
  takes the previous tool off a machine during `cargo xtask install` and goes once the last machine
  has switched.
- **A dependency is a decision.** Before adding one, check its latest stable version and its
  licence, declare it once in `[workspace.dependencies]`, and make `cargo xtask check --full` pass.
  Allowing a new licence in `deny.toml` is a separate decision.
- **Delete before adding.** A command or module nobody uses is removed, not kept.
- **Scope.** [docs/scope.md](docs/scope.md) lists what `ork` does and what it deliberately does
  not. A change that adds a command, a store or a harness changes that file first.

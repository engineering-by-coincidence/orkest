//! Behaviour tests. Each one runs the built binary inside a private sandbox:
//! an empty environment, its own home, and a PATH with nothing on it.

#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a panic in test support is a failed test, which is what it should be"
)]

mod consult;
mod files;
mod focus;
mod gate;
mod harness;
mod help;
mod herdr;
mod hook;
mod jev;
mod kiro;
mod mail;
mod mcp;
mod models;
mod opencode;
mod paths;
mod policy;
mod quota;
mod remote;
mod run;
mod sandbox;
mod setup;
mod status;
mod support;
mod terminal;
mod wake;
mod worker;
mod worktree;

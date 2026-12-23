//! The checks every change must pass, and the test runner.

use std::fs;

use crate::console::say;
use crate::context::Context;
use crate::{adapters, hooks, process, structure};

/// Tests run two at a time, because other agents share the machine.
const TEST: &[&str] = &["test", "--workspace", "--locked", "--", "--test-threads=2"];

const LINT: &[&str] = &[
    "clippy", "--workspace", "--all-targets", "--locked", "--", "-D", "warnings",
];

const LINT_FIX: &[&str] = &[
    "clippy", "--fix", "--allow-dirty", "--allow-staged", "--workspace", "--all-targets",
    "--locked",
];

/// Runs every check even after one fails, so a single run reports everything.
pub(crate) fn check(context: &Context, full: bool) -> bool {
    hooks::ensure_enabled(context);
    note_toolchain(context);
    let mut steps = vec![
        ("format", cargo(context, &["fmt", "--all", "--check"])),
        ("lint", cargo(context, LINT)),
        ("structure", structure::check(context)),
    ];
    if full {
        steps.push(("audit", audit(context)));
    }
    let report: Vec<String> = steps
        .iter()
        .map(|(name, passed)| format!("{name} {}", if *passed { "ok" } else { "FAILED" }))
        .collect();
    say(&format!("check: {}", report.join(", ")));
    steps.iter().all(|(_, passed)| *passed)
}

pub(crate) fn test(context: &Context) -> bool {
    hooks::ensure_enabled(context);
    let workspace = cargo(context, TEST);
    let adapters = adapters::test(context);
    workspace && adapters
}

pub(crate) fn bless(context: &Context) -> bool {
    process::run_without(
        context,
        &context.cargo,
        TEST,
        &[("ORK_BLESS", "1")],
        &context.cargo_without,
    )
}

pub(crate) fn fix(context: &Context) -> bool {
    let formatted = cargo(context, &["fmt", "--all"]);
    let linted = cargo(context, LINT_FIX);
    formatted && linted
}

fn cargo(context: &Context, arguments: &[&str]) -> bool {
    process::run_without(
        context,
        &context.cargo,
        arguments,
        &[],
        &context.cargo_without,
    )
}

fn audit(context: &Context) -> bool {
    if process::capture(context, &context.cargo, &["deny", "--version"]).is_none() {
        say(
            "audit: cargo-deny is not installed; install it with: cargo install --locked cargo-deny",
        );
        return false;
    }
    cargo(context, &["deny", "check"])
}

/// Says so when the local compiler is not the one CI pins, because lint results can then differ.
fn note_toolchain(context: &Context) {
    let Ok(toolchain_file) = fs::read_to_string(context.root.join("rust-toolchain.toml")) else {
        return;
    };
    let Some(pinned) = pinned_channel(&toolchain_file) else {
        return;
    };
    let Some(version) = process::capture(context, "rustc", &["--version"]) else {
        return;
    };
    let local = version.split_whitespace().nth(1).unwrap_or_default();
    if local != pinned {
        say(&format!(
            "toolchain: rustc {local} here, {pinned} pinned for CI; lint results can differ"
        ));
    }
}

fn pinned_channel(toolchain_file: &str) -> Option<&str> {
    toolchain_file.lines().find_map(|line| {
        let value = line
            .trim()
            .strip_prefix("channel")?
            .trim_start()
            .strip_prefix('=')?;
        Some(value.trim().trim_matches('"'))
    })
}

#[cfg(test)]
mod tests {
    use super::pinned_channel;

    #[test]
    fn the_pinned_channel_is_read_from_the_toolchain_file() {
        let file = "# comment\n[toolchain]\nchannel = \"1.100.1\"\ncomponents = [\"clippy\"]\n";
        assert_eq!(pinned_channel(file), Some("1.100.1"));
    }

    #[test]
    fn a_file_without_a_channel_pins_nothing() {
        assert_eq!(pinned_channel("[toolchain]\nprofile = \"minimal\"\n"), None);
    }
}

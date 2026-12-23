//! The checks every change must pass, and the test runner.

use std::fs;
use std::path::Path;

use crate::console::say;
use crate::context::Context;
use crate::{hooks, process, structure};

/// Tests run two at a time, because other agents share the machine.
const TEST: &[&str] = &["test", "--workspace", "--locked", "--", "--test-threads=2"];

const MACOS_ADAPTER_TESTS: &str = "adapters/macos/tests/run.sh";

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
    let macos = macos_adapter_tests(
        context,
        cfg!(target_os = "macos"),
        Path::new("xcrun"),
        MACOS_ADAPTER_TESTS,
    );
    workspace && macos
}

fn macos_adapter_tests(context: &Context, is_macos: bool, xcrun: &Path, script: &str) -> bool {
    if !is_macos {
        say("macos: left out (not macOS)");
        return true;
    }
    if process::capture(context, xcrun, &["--find", "swiftc"]).is_none() {
        say("macos: left out (xcrun swiftc is not available)");
        return true;
    }
    process::run_without(context, "sh", &[script], &[], &context.cargo_without)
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
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use super::{macos_adapter_tests, pinned_channel};
    use crate::context::Context;

    #[test]
    fn the_pinned_channel_is_read_from_the_toolchain_file() {
        let file = "# comment\n[toolchain]\nchannel = \"1.100.1\"\ncomponents = [\"clippy\"]\n";
        assert_eq!(pinned_channel(file), Some("1.100.1"));
    }

    #[test]
    fn a_file_without_a_channel_pins_nothing() {
        assert_eq!(pinned_channel("[toolchain]\nprofile = \"minimal\"\n"), None);
    }

    #[test]
    fn macos_adapter_tests_run_only_on_macos_with_xcrun() {
        let dir = std::env::temp_dir().join(format!("xtask-macos-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let ran = dir.join("ran");
        let ok_xcrun = dir.join("xcrun-ok");
        let bad_xcrun = dir.join("xcrun-bad");
        let pass_script = dir.join("pass.sh");
        let fail_script = dir.join("fail.sh");
        fs::write(&ok_xcrun, "#!/bin/sh\necho /usr/bin/swiftc\n").unwrap();
        fs::write(&bad_xcrun, "#!/bin/sh\nexit 1\n").unwrap();
        fs::write(
            &pass_script,
            format!("#!/bin/sh\necho ran >> '{}'\n", ran.display()),
        )
        .unwrap();
        fs::write(&fail_script, "#!/bin/sh\nexit 1\n").unwrap();
        for bin in [&ok_xcrun, &bad_xcrun] {
            fs::set_permissions(bin, fs::Permissions::from_mode(0o755)).unwrap();
        }

        let context = Context::capture();
        let pass = pass_script.to_str().unwrap();
        let fail = fail_script.to_str().unwrap();

        assert!(macos_adapter_tests(&context, false, &ok_xcrun, pass));
        assert!(!ran.exists());
        assert!(macos_adapter_tests(&context, true, &bad_xcrun, pass));
        assert!(!ran.exists());
        assert!(macos_adapter_tests(
            &context,
            true,
            Path::new("/no/such/xcrun"),
            pass
        ));
        assert!(!ran.exists());

        assert!(macos_adapter_tests(&context, true, &ok_xcrun, pass));
        assert!(ran.exists());
        assert!(!macos_adapter_tests(&context, true, &ok_xcrun, fail));

        let _ = fs::remove_dir_all(&dir);
    }
}

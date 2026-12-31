//! Exercise real locks with predictable capacity, even on a one-CPU test runner.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use ork_gate::{Gate, Holder, Policy, Sample};
use serde_json::Value;

use crate::support::{Running, Sandbox, wait_until};

const SPARE: Sample = Sample {
    processors: 8,
    busy_percent: 20,
    available_mib: 8192,
};

fn run(sandbox: &Sandbox, directory: &Path, exclusive: bool) -> Running {
    sandbox.script(
        "bin/cargo",
        "echo > started; while [ -e Cargo.toml ] && [ ! -e release ]; do /bin/sleep 0.01; done",
    );
    fs::write(directory.join("Cargo.toml"), "").expect("manifest");
    let mut args = vec!["gate"];
    if exclusive {
        args.push("--exclusive");
    }
    args.extend(["--", "cargo", "test"]);
    let first = sandbox.prepare(&args).in_dir(directory).start();
    wait_until("the first command to run", || {
        directory.join("started").exists()
    });
    first
}

fn release(first: Running, directory: &Path) {
    fs::write(directory.join("release"), "").expect("release");
    assert_eq!(first.finish().code, Some(0));
}

pub(super) fn status(sandbox: &Sandbox) -> Value {
    let report = sandbox.ork(&["status", "--json"]);
    assert_eq!(report.code, Some(0), "{}", report.stderr);
    serde_json::from_str::<Value>(&report.stdout)
        .expect("valid status")
        .get_mut("gate")
        .expect("gate status")
        .take()
}

fn check(directory: PathBuf) -> Holder {
    Holder {
        directory,
        harness: None,
        exclusion: None,
        pid: 22,
        command: "cargo test".into(),
    }
}

#[test]
fn a_focused_check_can_outlive_its_host_and_still_excludes_a_third_command() {
    let sandbox = Sandbox::new();
    let (main, second) = sandbox.repository();
    let first = run(&sandbox, &main, false);
    let gate = Gate::new(&sandbox.ork_home());
    let turn = gate
        .enter(
            &check(second),
            Policy::Focused,
            ork_sessions::worktree,
            || Ok(SPARE),
            |_| panic!("independent check was blocked"),
        )
        .unwrap();
    let both = status(&sandbox);
    assert_eq!(both["holder"]["pid"], first.id());
    assert_eq!(both["companion"]["pid"], 22);
    assert!(sandbox.ork(&["status"]).stdout.contains("gate check:"));
    fs::write(sandbox.path("check.sh"), "echo ran").unwrap();
    let echo = || sandbox.prepare(&["gate", "--", "/bin/sh", "check.sh"]);
    let nested = echo().env("ORK_GATE_HELD", "22").run();
    assert_eq!(nested.stdout, "ran\n");
    let third = echo().start();
    wait_until("the third to queue", || {
        status(&sandbox)["queue"][0]["holder"]["pid"] == third.id()
    });
    release(first, &main);
    wait_until("the remaining check", || {
        status(&sandbox)["queue"][0]["reason"] == "finishing check"
    });
    assert_eq!(status(&sandbox)["holder"]["pid"], 22);
    drop(turn);
    assert_eq!(third.finish().stdout, "ran\n");
    assert_eq!(status(&sandbox)["is_taken"], false);
}

#[test]
fn conflicts_and_explicit_exclusivity_show_up_in_the_queue() {
    for reason in [
        "exclusive holder", "same checkout", "shared directory", "exclusive command",
    ] {
        let sandbox = Sandbox::new();
        let (main, mut second) = sandbox.repository();
        let first = run(&sandbox, &main, reason == "exclusive holder");
        if reason == "same checkout" {
            second = main.join("src");
        }
        if reason == "shared directory" {
            fs::create_dir(main.join(".venv")).unwrap();
            symlink(main.join(".venv"), second.join(".venv")).unwrap();
        }
        let mut job = sandbox
            .prepare(&["gate", "--", "cargo", "test", "private_filter"])
            .in_dir(&second);
        if reason == "exclusive command" {
            job = job.env("CARGO_TARGET_DIR", main.join("target"));
        }
        let waiting = job.start();
        wait_until("queue entry", || status(&sandbox)["queue"].is_array());
        let report = sandbox.ork(&["status"]).stdout;
        assert!(report.contains(reason), "{report}");
        assert!(!report.contains("private_filter"));
        assert!(!status(&sandbox).to_string().contains("private_filter"));
        assert!(!second.join("started").exists());
        release(first, &main);
        assert_eq!(waiting.finish().code, Some(0));
        let done = status(&sandbox);
        assert_eq!(done["recent"]["runs"], 2);
        assert_eq!(done["recent"]["last"]["reason"], reason);
        assert!(done["queue"].is_null());
    }
}

#[test]
fn a_killed_waiter_does_not_leave_a_phantom_job() {
    let sandbox = Sandbox::new();
    let (main, _) = sandbox.repository();
    let first = run(&sandbox, &main, true);
    let waiting = sandbox.prepare(&["gate", "--", "cargo", "build"]).start();
    wait_until("the queue", || status(&sandbox)["queue"].is_array());
    let marker = sandbox
        .ork_home()
        .join("gate/waiting")
        .join(waiting.id().to_string());
    drop(waiting);
    assert!(status(&sandbox)["queue"].is_null());
    let next = sandbox.prepare(&["gate", "--", "cargo", "build"]).start();
    wait_until("the next waiter", || status(&sandbox)["queue"].is_array());
    assert!(!marker.exists());
    release(first, &main);
    assert_eq!(next.finish().code, Some(0));
    assert_eq!(
        super::stats::report(&sandbox)["periods"][0]["interrupted_waiters"],
        1
    );
}

#[test]
fn pressure_is_rechecked_while_the_primary_is_still_running() {
    let sandbox = Sandbox::new();
    let (main, second) = sandbox.repository();
    let first = run(&sandbox, &main, false);
    let gate = Gate::new(&sandbox.ork_home());
    let check = check(second);
    let turn = gate
        .enter(
            &check,
            Policy::Focused,
            ork_sessions::worktree,
            || {
                use std::sync::atomic::{AtomicBool, Ordering};
                static BUSY: AtomicBool = AtomicBool::new(true);
                let mut sample = SPARE;
                if BUSY.swap(false, Ordering::Relaxed) {
                    sample.busy_percent = 95;
                }
                Ok(sample)
            },
            |_| {
                let row = &status(&sandbox)["queue"][0];
                assert_eq!(row["reason"], "CPU busy");
                assert_eq!(row["pressure_at_start"]["busy_percent"], 95);
                assert!(
                    sandbox
                        .ork(&["status"])
                        .stdout
                        .contains("95% busy on 8 CPUs")
                );
            },
        )
        .unwrap();
    assert!(gate.holds(check.pid));
    drop(turn);
    assert_eq!(status(&sandbox)["holder"]["pid"], first.id());
    release(first, &main);
}

#[test]
fn timings_are_bounded_and_keep_arguments_and_paths_private() {
    let sandbox = Sandbox::new();
    fs::write(sandbox.path("check.sh"), "/bin/sleep 0.001; exit 3").unwrap();
    for _ in 0..41 {
        let run = sandbox.ork(&["gate", "--", "/bin/sh", "check.sh", "secret"]);
        assert_eq!(run.code, Some(3));
    }
    let recent = status(&sandbox)["recent"].take();
    assert_eq!(recent["runs"], 40);
    assert_eq!(
        super::stats::report(&sandbox)["periods"][0]["exclusive"]["failures"],
        41
    );
    assert_eq!(recent["failures"], 40);
    assert!(recent["run_ms"].as_u64().unwrap() > 0);
    let history = fs::read_to_string(sandbox.ork_home().join("gate/timings.json")).unwrap();
    assert!(!history.contains("secret") && !history.contains('/') && !history.contains("check.sh"));
}

#[test]
fn rotation_keeps_the_output_of_a_build_still_running() {
    let sandbox = Sandbox::new();
    let (main, _) = sandbox.repository();
    let first = run(&sandbox, &main, false);
    let active = super::logs(&sandbox).pop().unwrap();
    for index in 0..40 {
        fs::write(
            active.with_file_name(format!("999999999999-{index}.log")),
            "",
        )
        .unwrap();
    }
    let gate = Gate::new(&sandbox.ork_home());
    let another = gate.log().unwrap();
    assert!(active.is_file());
    assert!(another.path.is_file());
    assert_eq!(super::logs(&sandbox).len(), 40);
    release(first, &main);
}

#[test]
fn a_new_command_cannot_pass_a_waiter_between_polls() {
    let sandbox = Sandbox::new();
    let (main, second) = sandbox.repository();
    let first = run(&sandbox, &main, true);
    let gate = Gate::new(&sandbox.ork_home());
    let mut earlier = check(second);
    // Pid order is the opposite of arrival order, even for two tickets in one second.
    earlier.pid = u32::MAX;
    let mut late = None;
    let turn = gate
        .enter(
            &earlier,
            Policy::Exclusive,
            ork_sessions::worktree,
            || Ok(SPARE),
            |_| {
                release(first, &main);
                let job = super::gated(&sandbox, "echo > jumped").start();
                wait_until("the newcomer to queue or run", || {
                    sandbox.path("jumped").exists()
                        || status(&sandbox)["queue"]
                            .as_array()
                            .is_some_and(|q| q.len() == 2)
                });
                assert!(!sandbox.path("jumped").exists());
                let queue = status(&sandbox)["queue"].take();
                assert_eq!(queue[0]["holder"]["pid"], earlier.pid);
                assert_eq!(queue[1]["holder"]["pid"], job.id());
                assert_eq!(queue[1]["reason"], "earlier waiter");
                late = Some(job);
            },
        )
        .unwrap();
    assert!(!sandbox.path("jumped").exists());
    drop(turn);
    assert_eq!(late.unwrap().finish().code, Some(0));
    assert!(sandbox.path("jumped").exists());
    assert_eq!(
        super::stats::report(&sandbox)["periods"][0]["waited_behind"],
        1
    );
}

#[test]
fn large_completed_logs_rotate_without_removing_foreign_files() {
    let sandbox = Sandbox::new();
    let gate = Gate::new(&sandbox.ork_home());
    let directory = sandbox.ork_home().join("gate/logs");
    fs::create_dir_all(&directory).unwrap();
    let old = directory.join("000000000001-123.log");
    let new = directory.join("000000000002-456.log");
    let foreign = directory.join("notes.log");
    for path in [&old, &new, &foreign] {
        fs::File::create(path)
            .unwrap()
            .set_len(150 * 1024 * 1024)
            .unwrap();
    }
    let _log = gate.log().unwrap();
    assert!(!old.exists());
    assert!(new.exists());
    assert!(foreign.exists());
}

#[test]
fn an_oversized_log_does_not_evict_the_entire_history() {
    let sandbox = Sandbox::new();
    let gate = Gate::new(&sandbox.ork_home());
    let directory = sandbox.ork_home().join("gate/logs");
    fs::create_dir_all(&directory).unwrap();
    let small = directory.join("000000000003-456.log");
    let oversized = directory.join("000000000004-789.log");
    fs::write(&small, "useful").unwrap();
    fs::File::create(&oversized)
        .unwrap()
        .set_len(257 * 1024 * 1024)
        .unwrap();
    let _log = gate.log().unwrap();
    assert!(small.exists());
    assert!(!oversized.exists());
}

#[test]
fn verified_package_checks_can_share_while_a_build_waits_for_the_main_slot() {
    let sandbox = Sandbox::new();
    let (main, second) = sandbox.repository();
    fs::write(
        second.join("package.json"),
        r#"{"scripts":{
        "lint":"pnpm run lint:biome && pnpm run lint:ox",
        "lint:biome":"biome check .","lint:ox":"oxlint --deny-warnings",
        "typecheck":"tsc -p tsconfig.client.json && tsc -p tsconfig.server.json"
    }}"#,
    )
    .unwrap();
    let first = run(&sandbox, &main, false);
    let earlier = sandbox
        .prepare(&["gate", "--", "cargo", "build"])
        .in_dir(&main)
        .start();
    wait_until("build in line", || status(&sandbox)["queue"].is_array());
    let gate = Gate::new(&sandbox.ork_home());
    for verb in ["lint", "typecheck"] {
        let policy =
            Policy::in_directory(&["pnpm".into(), "run".into(), verb.into()], Some(&second));
        assert_eq!(policy, Policy::Focused);
        let turn = gate
            .enter(
                &check(second.clone()),
                policy,
                ork_sessions::worktree,
                || Ok(SPARE),
                |_| panic!("a waiting build should not reserve an idle companion slot"),
            )
            .unwrap();
        let both = status(&sandbox);
        assert_eq!(both["companion"]["pid"], 22);
        assert_eq!(both["queue"][0]["holder"]["pid"], earlier.id());
        drop(turn);
    }
    release(first, &main);
    assert_eq!(earlier.finish().code, Some(0));
}

#[test]
fn package_aliases_do_not_disguise_unsafe_work() {
    let sandbox = Sandbox::new();
    let (main, _) = sandbox.repository();
    let policy = |cmd: &str| {
        Policy::in_directory(
            &cmd.split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
            Some(&main),
        )
    };
    for scripts in [
        r#"{"lint":"pnpm run lint"}"#,
        r#"{"lint":"oxlint","prelint":"vitest run"}"#,
        r#"{"lint":"biome check .","postlint":"node write.js"}"#,
        r#"{"lint":"oxlint --fix"}"#,
        r#"{"lint":"tsc -p ../shared.json"}"#,
        r#"{"lint":"tsc -p x;evil.json"}"#,
        r#"{"lint":"node bench.js"}"#,
    ] {
        fs::write(
            main.join("package.json"),
            format!(r#"{{"scripts":{scripts}}}"#),
        )
        .unwrap();
        assert_eq!(policy("pnpm run lint"), Policy::Exclusive);
    }
    fs::write(
        main.join("package.json"),
        r#"{"scripts":{"lint":"oxlint","build":"vite build"}}"#,
    )
    .unwrap();
    assert_eq!(policy("npm run lint"), Policy::Focused);
    assert_eq!(policy("npx vitest run a.test.ts"), Policy::Exclusive);
    let bin = main.join("node_modules/.bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("vitest"), "").unwrap();
    assert_eq!(policy("npx vitest run a.test.ts"), Policy::Focused);
    assert_eq!(
        policy("npx vitest run test/visual/a.test.ts"),
        Policy::Exclusive
    );
    assert_eq!(policy("pnpm run lint --fix"), Policy::Exclusive);
    assert_eq!(policy("pnpm run build"), Policy::Primary);
    assert_eq!(
        policy("pnpm exec vitest run --project unit a.test.ts"),
        Policy::Focused
    );
    assert_eq!(
        policy("pnpm exec vitest run browser.test.ts"),
        Policy::Exclusive
    );
}

#[test]
fn package_suites_can_host_checks_but_respect_exclusive_and_resource_flags() {
    let sandbox = Sandbox::new();
    let (main, _) = sandbox.repository();
    sandbox.script("bin/pnpm", "exit 0");
    fs::write(
        main.join("package.json"),
        r#"{"scripts":{
        "check":"pnpm run check:static && pnpm test && wrangler deploy --dry-run",
        "check:static":"pnpm run build && pnpm run lint && pnpm run check:assets",
        "check:assets":"node scripts/check-assets.ts",
        "build":"node scripts/build.ts","lint":"biome check .",
        "pretest":"node scripts/build.ts","test":"vitest run"
    }}"#,
    )
    .unwrap();
    for (args, expected) in [
        (vec!["gate", "--", "pnpm", "run", "check"], "primary"),
        (vec!["gate", "--", "pnpm", "run", "lint"], "focused"),
        (
            vec!["gate", "--exclusive", "--", "pnpm", "run", "check"],
            "exclusive",
        ),
        (
            vec!["gate", "--exclusive", "--", "pnpm", "run", "lint"],
            "exclusive",
        ),
    ] {
        let output = sandbox.prepare(&args).in_dir(&main).run();
        assert_eq!(output.code, Some(0), "{}", output.stderr);
        assert_eq!(status(&sandbox)["recent"]["last"]["policy"], expected);
    }
    let run = sandbox
        .prepare(&["gate", "--", "pnpm", "run", "lint"])
        .in_dir(&main)
        .env("DATABASE_URL", "local")
        .run();
    assert_eq!(run.code, Some(0));
    assert_eq!(status(&sandbox)["recent"]["last"]["policy"], "exclusive");
}

#[test]
fn independent_build_waits_for_more_headroom_than_a_focused_check() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let sandbox = Sandbox::new();
    let (main, second) = sandbox.repository();
    let first = run(&sandbox, &main, false);
    let gate = Gate::new(&sandbox.ork_home());
    let mut job = check(second);
    job.command = "cargo build".into();
    let turn = gate
        .enter(
            &job,
            Policy::Primary,
            ork_sessions::worktree,
            || {
                static BUSY: AtomicBool = AtomicBool::new(true);
                let busy_percent = if BUSY.swap(false, Ordering::Relaxed) {
                    75
                } else {
                    50
                };
                let sample = Sample {
                    processors: 24,
                    busy_percent,
                    available_mib: 12288,
                };
                assert_eq!(sample.pressure(), None);
                Ok(sample)
            },
            |_| assert_eq!(status(&sandbox)["queue"][0]["reason"], "CPU busy"),
        )
        .unwrap();
    assert_eq!(status(&sandbox)["companion"]["pid"], job.pid);
    drop(turn);
    release(first, &main);
}

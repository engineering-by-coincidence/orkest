//! Day boundaries, overlap and privacy of the gate report.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use ork_gate::Gate;
use serde_json::{Value, json};

use crate::support::Sandbox;

const DAY: u64 = 86_400;
const TODAY: u64 = 23_456;

pub(super) fn report(sandbox: &Sandbox) -> Value {
    let run = sandbox.ork(&["gate", "--stats", "--json"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    serde_json::from_str(&run.stdout).expect("structured report")
}

fn file(sandbox: &Sandbox, day: u64) -> PathBuf {
    let dir = sandbox.ork_home().join("gate/trends");
    fs::create_dir_all(&dir).expect("trend directory");
    dir.join(format!("{day}.jsonl"))
}

fn fixture(sandbox: &Sandbox, day: u64, events: &[Value]) {
    let lines: Vec<_> = events.iter().map(Value::to_string).collect();
    fs::write(file(sandbox, day), lines.join("\n")).expect("journal");
}

fn completed(day: u64, offset: u64, duration: u64, wait: u64, joined: bool) -> Value {
    json!({
        "event":"completed", "finished_ms":day * DAY * 1000 + offset,
        "wait_ms":wait, "run_ms":duration, "success":true, "joined":joined,
        "policy": if joined {"focused"} else {"primary"}, "reason":null
    })
}

fn at_today(sandbox: &Sandbox) -> Value {
    let report = Gate::new(&sandbox.ork_home())
        .stats(TODAY * DAY + 1000)
        .expect("read stats");
    serde_json::to_value(report).expect("stats JSON")
}

#[test]
fn stats_do_not_start_a_command_or_require_a_previous_run() {
    let sandbox = Sandbox::new();
    let run = sandbox.ork(&["gate", "--stats"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stdout.contains("No gate measurements"));
    assert_eq!(report(&sandbox)["daily"], json!([]));
    for args in [
        vec!["gate", "--stats", "--exclusive"],
        vec!["gate", "--stats", "--", "cargo", "test"],
    ] {
        assert_eq!(sandbox.ork(&args).code, Some(2));
    }
    assert!(!sandbox.ork_home().exists());
}

#[test]
fn overlap_is_the_intersection_in_either_finish_order_including_midnight() {
    let sandbox = Sandbox::new();
    let mut build = completed(TODAY, 4000, 1000, 150, true);
    *build.get_mut("policy").unwrap() = json!("primary");
    // The first host ran from -2s to -0.5s. The check ran from -1s to +0.5s.
    fixture(
        &sandbox,
        TODAY - 1,
        &[completed(TODAY - 1, DAY * 1000 - 500, 1500, 0, false)],
    );
    fixture(
        &sandbox,
        TODAY,
        &[
            // Finish events may be written out of order, several checks can share a host.
            completed(TODAY, 9000, 7000, 0, false),
            completed(TODAY, 500, 1500, 150, true),
            build,
            completed(TODAY, 8000, 1500, 300, true),
            // No recorded host. The command counts, its runtime cannot prove any overlap.
            completed(TODAY, 12000, 800, 150, true),
        ],
    );
    let stats = at_today(&sandbox);
    let week = &stats["periods"][0];
    assert_eq!(week["overlap_ms"], 3000);
    assert_eq!(week["shared"]["runs"], 4);
    assert_eq!(week["primary_shared"]["runs"], 1);
    assert_eq!(week["focused_shared"]["runs"], 3);
    assert_eq!(week["primary_with_check"]["runs"], 2);
    assert_eq!(week["primary_without_check"]["runs"], 0);
    assert_eq!(week["all"]["runs"], 6);
    assert_eq!(stats["daily"][0]["overlap_ms"], 0);
    assert_eq!(stats["daily"][1]["overlap_ms"], 3000);
    assert_eq!(week["active_days"], 2);
}

fn stats_with_a_queued_failure() -> Value {
    let sandbox = Sandbox::new();
    let mut queued = completed(TODAY, 10_000, 20, 90_000, false);
    let fields = queued.as_object_mut().expect("completed command");
    fields.insert("policy".into(), json!("focused"));
    fields.insert("success".into(), json!(false));
    fields.insert("reason".into(), json!("CPU busy"));
    let mut alone = completed(TODAY, 12_000, 50, 1, false);
    *alone.get_mut("policy").expect("command policy") = json!("focused");
    fixture(
        &sandbox,
        TODAY,
        &[queued, alone, json!({"event":"interrupted","count":2})],
    );
    for age in [6, 7, 13, 14, 29, 30, 59, 60, 89, 90] {
        fixture(
            &sandbox,
            TODAY - age,
            &[completed(TODAY - age, 1000, 500, 100, false)],
        );
    }
    at_today(&sandbox)
}

#[test]
fn each_period_counts_only_the_days_inside_its_window() {
    let stats = stats_with_a_queued_failure();
    let periods = &stats["periods"];
    assert_eq!(periods[0]["all"]["runs"], 3);
    assert_eq!(periods[1]["all"]["runs"], 2);
    assert_eq!(periods[2]["all"]["runs"], 7);
    assert_eq!(periods[3]["all"]["runs"], 2);
    assert_eq!(periods[4]["all"]["runs"], 11);
    assert_eq!(stats["daily"].as_array().unwrap().len(), 10);
}

#[test]
fn weekly_groups_do_not_hide_failures_or_long_waits() {
    let stats = stats_with_a_queued_failure();
    let week = &stats["periods"][0];
    assert_eq!(week["all"]["waits_over_60s"], 1);
    assert_eq!(week["all"]["p50_wait_ms"], 100);
    assert_eq!(week["all"]["p95_wait_ms"], 90_000);
    assert_eq!(week["all"]["p95_turnaround_ms"], 90_020);
    assert_eq!(week["primary_without_check"]["runs"], 1);
    assert_eq!(week["focused_queued"]["failures"], 1);
    assert_eq!(week["focused_no_queue"]["failures"], 0);
    assert_eq!(week["blockers"]["CPU busy"]["wait_ms"], 90_000);
    assert_eq!(week["interrupted_waiters"], 2);
}

#[test]
fn a_torn_line_is_reported_and_does_not_break_either_following_run() {
    let sandbox = Sandbox::new();
    let today = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        / DAY;
    fs::write(file(&sandbox, today), "{\"event\":").unwrap();
    fs::write(sandbox.path("check.sh"), "echo private-output").unwrap();
    for _ in 0..2 {
        let run = sandbox.ork(&["gate", "--", "/bin/sh", "check.sh", "secret-argument"]);
        assert_eq!(run.code, Some(0));
    }
    let stats = report(&sandbox);
    assert_eq!(stats["unreadable_records"], 1);
    assert_eq!(stats["periods"][0]["all"]["runs"], 2);
    let text = sandbox.ork(&["gate", "--stats"]).stdout;
    assert!(
        text.contains("Skipped 1") && text.contains("Wait p95") && text.contains("Focused, shared")
    );
    let raw = fs::read_to_string(file(&sandbox, today)).unwrap();
    for word in [
        "secret-argument", "private-output", "check.sh", "/", "pid", "directory", "sample",
    ] {
        assert!(!raw.contains(word), "{word} in {raw}");
    }
}

#[test]
fn rotation_prunes_only_expired_measurements() {
    let sandbox = Sandbox::new();
    let today = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        / DAY;
    let expired = file(&sandbox, today - 90);
    let recent = file(&sandbox, today - 88);
    let other = expired.with_extension("txt");
    for path in [&expired, &recent, &other] {
        fs::write(path, "").unwrap();
    }
    fs::write(sandbox.path("check.sh"), "exit 0").unwrap();
    assert_eq!(
        sandbox.ork(&["gate", "--", "/bin/sh", "check.sh"]).code,
        Some(0)
    );
    assert!(!expired.exists());
    assert!(other.is_file() && recent.is_file());
}

#[test]
fn a_failed_journal_write_preserves_the_exit_code_and_short_history() {
    let sandbox = Sandbox::new();
    let gate = sandbox.ork_home().join("gate");
    fs::create_dir_all(&gate).unwrap();
    fs::write(gate.join("trends"), "unrelated").unwrap();
    fs::write(sandbox.path("check.sh"), "exit 7").unwrap();
    assert_eq!(
        sandbox.ork(&["gate", "--", "/bin/sh", "check.sh"]).code,
        Some(7)
    );
    assert!(gate.join("timings.json").is_file());
    assert_eq!(
        fs::read_to_string(gate.join("trends")).unwrap(),
        "unrelated"
    );
}

#[test]
fn measured_waits_do_not_charge_all_elapsed_time_to_the_last_blocker() {
    let s = Sandbox::new();
    let mut first = completed(TODAY, 21000, 500, 20000, true);
    first["reason"] = json!("CPU busy");
    first["wait_by_reason_ms"] = json!({"earlier waiter": 18000, "CPU busy": 1200});
    let mut legacy = completed(TODAY, 36000, 500, 12000, false);
    legacy["policy"] = json!("exclusive");
    legacy["reason"] = json!("exclusive command");
    fixture(&s, TODAY, &[first, legacy]);
    let stats = at_today(&s);
    let week = &stats["periods"][0];
    assert_eq!(
        week["wait_by_reason_ms"],
        json!({"earlier waiter":18000,"CPU busy":1200})
    );
    assert_eq!(week["exclusive_causes"], json!({}));
    assert_eq!(week["exclusive"]["runs"], 1);
}

#[test]
fn a_late_short_peer_cannot_hide_overlap_with_a_long_peer() {
    let s = Sandbox::new();
    fixture(
        &s,
        TODAY,
        &[
            completed(TODAY, 100, 100, 0, false),
            completed(TODAY, 120, 10, 0, true),
            completed(TODAY, 200, 190, 0, true),
        ],
    );
    let stats = at_today(&s);
    assert_eq!(stats["periods"][0]["primary_with_check"]["runs"], 1);
    assert_eq!(stats["periods"][0]["overlap_ms"], 90);
}

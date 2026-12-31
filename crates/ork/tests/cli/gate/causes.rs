//! Exercise live labels, transfer of the lock, and the privacy boundary of both histories.
use super::scheduling::status;
use super::stats::report;
use crate::support::{Sandbox, wait_until};
use std::fs;

#[test]
fn waiting_agents_see_why_sharing_is_blocked_and_stats_record_the_actual_owner() {
    let sandbox = Sandbox::new();
    sandbox.script(
        "bin/cargo",
        "while [ -f bin/cargo ] && [ ! -e release ]; do /bin/sleep 0.02; done",
    );
    let first = sandbox
        .prepare(&["gate", "--exclusive", "--", "cargo", "build"])
        .start();
    wait_until("explicit owner", || {
        status(&sandbox)["holder"]["exclusion"] == "explicit"
    });
    let second = sandbox
        .prepare(&["gate", "--", "cargo", "test", "private_filter"])
        .env("DATABASE_URL", "private_database")
        .start();
    wait_until("resource waiter", || {
        status(&sandbox)["queue"][0]["holder"]["exclusion"] == "shared_resource"
    });
    let text = sandbox.ork(&["status"]).stdout;
    assert!(
        text.contains("requested --exclusive") && text.contains("shared resource setting"),
        "{text}"
    );
    fs::write(sandbox.path("release"), "").unwrap();
    assert_eq!(first.finish().code, Some(0));
    assert_eq!(second.finish().code, Some(0));
    let stats = report(&sandbox);
    let week = &stats["periods"][0];
    assert_eq!(week["exclusive_causes"]["explicit"]["runs"], 1);
    assert_eq!(week["exclusive_causes"]["shared_resource"]["runs"], 1);
    assert!(
        week["wait_by_reason_ms"]["exclusive holder (requested --exclusive)"]
            .as_u64()
            .unwrap()
            > 0
    );
    for data in [
        text,
        stats.to_string(),
        fs::read_to_string(sandbox.ork_home().join("gate/timings.json")).unwrap(),
    ] {
        assert!(!data.contains("private_"), "{data}");
    }
}

#[test]
fn sensitive_filters_and_unverified_commands_have_distinct_causes() {
    let s = Sandbox::new();
    s.script("bin/cargo", "exit 0");
    s.script("bin/make", "exit 0");
    for (args, cause) in [
        (&["cargo", "test", "visual_private"][..], "sensitive"),
        (&["make", "build"][..], "unverified"),
        (&["cargo", "test", "small_case"][..], ""),
    ] {
        let mut cmd = vec!["gate", "--"];
        cmd.extend_from_slice(args);
        assert_eq!(s.ork(&cmd).code, Some(0));
        let last = &status(&s)["recent"]["last"];
        assert_eq!(last["exclusion"].as_str().unwrap_or_default(), cause);
    }
    let stats = report(&s);
    assert_eq!(
        stats["periods"][0]["exclusive_causes"]["unverified"]["runs"],
        1
    );
    assert_eq!(
        stats["periods"][0]["exclusive_causes"]["sensitive"]["runs"],
        1
    );
    assert!(!stats.to_string().contains("visual_private"));
}

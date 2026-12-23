//! Request lifetimes, using shell stand-ins rather than any installed agent CLI.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

use serde_json::json;

use crate::app_server::AppServer;
use crate::process::{CallError, run_with};

struct Marker(PathBuf);

impl Marker {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "ork-quota-process-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        Self(std::env::temp_dir().join(name))
    }

    fn command(&self, then: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command
            .args([
                "-c",
                &format!("(/bin/sleep 0.3; echo survived > \"$1\") &\n{then}"),
                "probe",
            ])
            .arg(&self.0)
            .env_clear();
        command
    }
}

impl Drop for Marker {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn helpers_end_after_both_a_finished_and_a_timed_out_request() {
    for then in ["echo done", "wait"] {
        let marker = Marker::new();
        let result = run_with(&mut marker.command(then), "", Duration::from_millis(50));
        if then == "wait" {
            assert!(matches!(result, Err(CallError::Slow)));
        } else {
            assert_eq!(result.unwrap(), b"done\n");
        }
        thread::sleep(Duration::from_millis(350));
        assert!(!marker.0.exists(), "a helper outlived the request");
    }
}

#[test]
fn an_rpc_deadline_ends_helpers_even_amid_notifications() {
    let marker = Marker::new();
    let script = r#"read -r request
while :; do echo '{"method":"notice"}'; /bin/sleep 0.001; done"#;
    let mut server =
        AppServer::connect(&mut marker.command(script), Duration::from_millis(50), true).unwrap();
    assert!(matches!(
        server.ask("initialize", &json!({})),
        Err(CallError::Slow)
    ));
    drop(server);
    thread::sleep(Duration::from_millis(350));
    assert!(!marker.0.exists(), "an RPC helper outlived its deadline");
}

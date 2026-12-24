//! Stands in for the engine of Kiro: it calls the hook and has the files that Kiro writes.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::{Value, json};

use crate::support::{Conversation, Sandbox};

/// The process of the terminal UI, which starts the engine.
const UI: u32 = 4242;

/// A long-lived process standing for Kiro's `acp-server.js` engine, calling `ork hook kiro` with
/// `KIRO_SESSION_ID` and `KIRO_HOME` so `ork` sees its pid as `parent`.
pub(super) struct Engine {
    process: Conversation,
    kiro_home: PathBuf,
    sid_file: PathBuf,
    out: PathBuf,
    pub(super) pid: u32,
}

impl Engine {
    pub(super) fn start(sandbox: &Sandbox, kiro_home: &Path, initial_sid: &str) -> Self {
        let ork = env!("CARGO_BIN_EXE_ork");
        let n = next_id();
        let inp = sandbox.path(&format!("kiro-in-{n}"));
        let out = sandbox.path(&format!("kiro-out-{n}"));
        let sid_file = sandbox.path(&format!("kiro-sid-{n}"));
        fs::write(&sid_file, initial_sid).expect("sid file can be written");
        let script = format!(
            "echo $$\nwhile IFS= read -r line; do\n  \
               sid=$(/bin/cat '{}')\n  \
               printf '%s' \"$line\" > '{}'\n  \
               KIRO_SESSION_ID=\"$sid\" '{ork}' hook kiro < '{}' > '{}'\n  \
               echo done\n\
             done",
            sid_file.display(),
            inp.display(),
            inp.display(),
            out.display(),
        );
        let runner = sandbox.script(&format!("kiro-eng-{n}"), &script);
        let process = sandbox
            .program(runner.to_str().expect("runner path is UTF-8"), &[])
            .env("KIRO_HOME", kiro_home)
            .env("KIRO_TURN_MARKER_DIR", sandbox.path("turns"))
            .converse();
        let pid: u32 = process
            .hear()
            .trim()
            .parse()
            .expect("engine prints its pid");
        write_lease(kiro_home, initial_sid, "kiro-cli");
        Self {
            process,
            kiro_home: kiro_home.to_owned(),
            sid_file,
            out,
            pid,
        }
    }

    pub(super) fn set_session(&self, sid: &str) {
        fs::write(&self.sid_file, sid).expect("sid file can be updated");
        write_lease(&self.kiro_home, sid, "kiro-cli");
    }

    pub(super) fn hook(&mut self, event: &Value) -> String {
        self.process.say(event.to_string());
        let _ = self.process.hear();
        fs::read_to_string(&self.out).unwrap_or_default()
    }
}

fn next_id() -> u32 {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    COUNT.fetch_add(1, Ordering::Relaxed)
}

pub(super) fn kiro_event(hook_name: &str, sid: &str, cwd: &Path, extra: Value) -> Value {
    let mut base = json!({
        "hook_event_name": hook_name,
        "session_id": sid,
        "cwd": cwd,
    });
    if let Value::Object(extra) = extra {
        base.as_object_mut()
            .expect("event is an object")
            .extend(extra);
    }
    base
}

pub(super) fn write_session_meta(kiro_home: &Path, sid: &str, model: &str, effort: Option<&str>) {
    let dir = kiro_home.join("sessions/a1b2c3d4").join(sid);
    fs::create_dir_all(&dir).expect("session dir can be created");
    let payload = json!({
        "id": sid,
        "modelId": model,
        "effortLevel": effort,
    });
    fs::write(dir.join("session.json"), payload.to_string()).expect("session.json can be written");
}

/// What Kiro writes when a session opens. A run without a window names another client.
pub(super) fn write_lease(kiro_home: &Path, sid: &str, client: &str) {
    let leases = kiro_home.join("session-leases");
    fs::create_dir_all(&leases).expect("leases dir can be created");
    let lease = json!({ "pid": 1, "parentPid": UI, "clientName": client });
    fs::write(leases.join(format!("{sid}.lease")), lease.to_string())
        .expect("lease file can be written");
}

pub(super) fn write_turn_marker(sandbox: &Sandbox) -> PathBuf {
    let markers = sandbox.path("turns");
    fs::create_dir_all(&markers).expect("turn-markers dir can be created");
    let marker = markers.join(format!("{UI}-1798141230000.json"));
    fs::write(&marker, "{}").expect("turn marker can be written");
    marker
}

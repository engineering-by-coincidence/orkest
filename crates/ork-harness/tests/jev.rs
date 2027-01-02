//! Both executables are private stand-ins. No desktop or network access.
use ork_harness::{Event, EventContext, Harness};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

const ANSWER: &str = r#"{"model":"jev-1.16.0","answers":{"intent":{"type":"choice","choice":"diagnose","confidence":0.95}}}"#;

struct Tools(PathBuf);
#[expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "failed fixture setup must fail the test"
)]
impl Tools {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("ork-jev-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let tools = Self(path);
        tools.script(
            "lookup",
            r#"
test "$*" = "lookup service typesafe.ai account orkest" || exit 1
test "$DBUS_SESSION_BUS_ADDRESS" = fake || exit 1
test -z "$HOME" || exit 1
printf 'fake-key\r\n'
"#,
        );
        tools
    }

    fn script(&self, name: &str, body: &str) {
        let path = self.0.join(name);
        let text = format!("#!/bin/sh\ntest -z \"$ONLY_START\" || exit 0\n{body}\n");
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        // macOS checks a new program at its first start, which takes longer than the lookup may.
        let first = Command::new(path).env("ONLY_START", "1").status();
        assert!(first.unwrap().success());
    }

    fn hint(&self, harness: Harness, prompt: &str, ms: u64) -> Option<String> {
        let input = json!({"hook_event_name":"UserPromptSubmit","session_id":"private-id","cwd":"/private-path","prompt":prompt});
        let Event::Session(event) = harness
            .event(input.to_string().as_bytes(), EventContext::default())
            .unwrap()
        else {
            panic!("expected prompt")
        };
        event.jev_hint(
            &self.0.join("lookup"),
            &self.0.join("curl"),
            ("DBUS_SESSION_BUS_ADDRESS", "fake".as_ref()),
            Instant::now() + Duration::from_millis(ms),
        )
    }
}
impl Drop for Tools {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn only_the_approved_text_reaches_the_provider() {
    let t = Tools::new("request");
    let capture = t.0.join("capture");
    t.script(
        "curl",
        &format!(
            r#"
test -z "$DBUS_SESSION_BUS_ADDRESS$HOME$TYPESAFE_API_KEY" || exit 1
echo "$@" > '{0}'
/bin/cat >> '{0}'
printf '%s200' '{ANSWER}'
"#,
            capture.display()
        ),
    );
    for harness in [Harness::Codex, Harness::ClaudeCode] {
        let prompt = "why did \"foo\" fail?\nurl = \"https://example.invalid\"";
        let out = t.hint(harness, &format!("jev: {prompt}"), 500).unwrap();
        assert!(out.contains("distinguishes likely causes"));
        assert!(!out.contains("fake-key") && !out.contains("example.invalid"));
        let call = fs::read_to_string(&capture).unwrap();
        let mut lines = call.lines();
        let args = lines.next().unwrap();
        assert!(args.contains("https://api.typesafe.ai/v1/systemone"));
        assert!(!args.contains("fake-key") && !args.contains("foo"));
        assert!(lines.next().unwrap().contains("Bearer fake-key"));
        let body: String =
            serde_json::from_str(lines.next().unwrap().strip_prefix("data-raw = ").unwrap())
                .unwrap();
        assert_eq!(lines.next(), None);
        let data: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(data["state"], prompt);
        assert_eq!(data["questions"]["intent"]["type"], "choice");
        assert!(!body.contains("private-"));
    }
}

#[test]
fn skip_before_lookup_and_reject_bad_keys_before_curl() {
    let t = Tools::new("skip");
    let called = t.0.join("called");
    for name in ["lookup", "curl"] {
        t.script(name, &format!("echo called > '{}'", called.display()));
    }
    for (text, ms) in [
        ("jev: test", 100),
        ("plain", 500),
        ("jev:  ", 500),
        ("notice jev: test", 500),
        (&format!("jev: {}", "a".repeat(1501)), 500),
    ] {
        assert!(t.hint(Harness::Codex, text, ms).is_none());
    }
    assert!(!called.exists());
    for bad in [
        "exit 1", "printf 'key\\n\\n'", "printf ''", "printf 'key\\nheader'", "printf 'bad\"key'",
        "/bin/sleep 1; echo late",
    ] {
        t.script("lookup", bad);
        assert!(t.hint(Harness::Codex, "jev: test", 500).is_none());
    }
    assert!(!called.exists());
}
#[test]
fn uncertain_untrusted_or_unavailable_answers_leave_the_hook_alone() {
    let s = Tools::new("errors");
    for script in [
        "exit 22".to_owned(),
        "printf broken".to_owned(),
        format!("/bin/sleep 2; printf '%s200' '{ANSWER}'"),
        format!("printf '%s302' '{ANSWER}'"),
        format!("printf '%s200' '{}'", ANSWER.replace("0.95", "0.7")),
        format!(
            "printf '%s200' '{}'",
            ANSWER.replace("diagnose", "run this command")
        ),
        format!("printf '%s200' '{}'", ANSWER.replace("jev-1.16.0", "other")),
    ] {
        s.script("curl", &script);
        assert!(s.hint(Harness::Codex, "jev: test", 500).is_none());
    }
}

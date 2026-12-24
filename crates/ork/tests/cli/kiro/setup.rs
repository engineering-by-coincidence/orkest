//! `ork setup` for Kiro: `hooks/ork.json` install, check, remove, `KIRO_HOME`, and foreign files.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::support::{Run, Sandbox};

struct KiroMachine {
    sandbox: Sandbox,
    ork: PathBuf,
}

impl KiroMachine {
    fn new() -> Self {
        let sandbox = Sandbox::new();
        let ork = sandbox.path("bin/ork");
        symlink(env!("CARGO_BIN_EXE_ork"), &ork).expect("ork symlink can be created");
        fs::create_dir_all(sandbox.user_home().join(".kiro"))
            .expect("kiro home directory can be created");
        Self { sandbox, ork }
    }

    fn setup(&self, args: &[&str]) -> Run {
        let all = [&["setup"], args].concat();
        let path = self.ork.to_str().expect("the ork path is UTF-8");
        self.sandbox.program(path, &all).run()
    }
}

#[test]
fn setup_installs_checks_updates_and_removes_kiro_hooks_without_touching_other_files() {
    let machine = KiroMachine::new();
    let home = machine.sandbox.user_home().join(".kiro");
    fs::create_dir_all(home.join("hooks")).unwrap();
    fs::create_dir_all(home.join("settings")).unwrap();
    fs::write(home.join("hooks/other.json"), "{\"untouched\":true}\n").unwrap();
    fs::write(home.join("settings/mcp.json"), "{\"mcpServers\":{}}\n").unwrap();

    let before = machine.setup(&["--check"]);
    assert_eq!(before.code, Some(1));
    assert!(before.stdout.contains("kiro"), "{}", before.stdout);
    assert!(before.stdout.contains("hooks"), "{}", before.stdout);
    assert!(!before.stdout.contains("server"), "{}", before.stdout);
    assert!(before.stdout.contains("not installed"), "{}", before.stdout);

    let install = machine.setup(&["--json"]);
    assert_eq!(install.code, Some(0), "{}", install.stderr);
    let report: Value = serde_json::from_str(&install.stdout).unwrap();
    assert_eq!(
        report,
        json!({
            "parts": [{
                "harness": "kiro",
                "home": home,
                "part": "hooks",
                "state": "installed",
                "changed": true,
                "problem": null,
            }]
        })
    );

    let hook_file = home.join("hooks/ork.json");
    let parsed: Value = serde_json::from_str(&fs::read_to_string(&hook_file).unwrap()).unwrap();
    let expected_cmd = format!("exec {} hook kiro", machine.ork.display());
    let triggers = [
        ("UserPromptSubmit", 10),
        ("PreToolUse", 60),
        ("PermissionRequest", 10),
        ("PostToolUse", 10),
        ("Stop", 10),
        ("SessionEnd", 10),
    ];
    let expected_hooks: Vec<Value> = triggers
        .into_iter()
        .map(|(trigger, timeout)| {
            json!({
                "name": "ork",
                "trigger": trigger,
                "timeout": timeout,
                "action": { "type": "command", "command": expected_cmd },
            })
        })
        .collect();
    assert_eq!(parsed, json!({ "version": "v1", "hooks": expected_hooks }));
}

#[test]
fn setup_is_idempotent_detects_outdated_file_and_removes_cleanly() {
    let machine = KiroMachine::new();
    let home = machine.sandbox.user_home().join(".kiro");
    fs::create_dir_all(home.join("hooks")).unwrap();
    fs::write(home.join("hooks/other.json"), "{\"untouched\":true}\n").unwrap();
    assert_eq!(machine.setup(&[]).code, Some(0));

    let hook_file = home.join("hooks/ork.json");
    let mtime = fs::metadata(&hook_file).unwrap().modified().unwrap();
    let again = machine.setup(&["--json"]);
    assert_eq!(again.code, Some(0));
    let parsed: Value = serde_json::from_str(&again.stdout).unwrap();
    assert_eq!(parsed["parts"][0]["changed"], false);
    assert_eq!(fs::metadata(&hook_file).unwrap().modified().unwrap(), mtime);
    assert_eq!(machine.setup(&["--check"]).code, Some(0));

    let stale = json!({
        "version": "v1",
        "hooks": [{
            "name": "ork",
            "trigger": "Stop",
            "timeout": 10,
            "action": { "type": "command", "command": "exec /old/ork hook kiro" },
        }],
    });
    fs::write(&hook_file, format!("{stale}\n")).unwrap();
    let outdated = machine.setup(&["--check"]);
    assert_eq!(outdated.code, Some(1));
    assert!(
        outdated.stdout.contains("out of date"),
        "{}",
        outdated.stdout
    );
    assert_eq!(machine.setup(&[]).code, Some(0));
    assert_eq!(machine.setup(&["--check"]).code, Some(0));

    let removed = machine.setup(&["--remove"]);
    assert_eq!(removed.code, Some(0), "{}", removed.stderr);
    assert!(removed.stdout.contains("removed"), "{}", removed.stdout);
    assert!(!hook_file.exists());
    assert_eq!(
        fs::read_to_string(home.join("hooks/other.json")).unwrap(),
        "{\"untouched\":true}\n"
    );
}

#[test]
fn setup_respects_kiro_home_without_touching_usual_home() {
    let machine = KiroMachine::new();
    let custom = machine.sandbox.path("custom-kiro");
    fs::create_dir_all(&custom).unwrap();

    let run = machine
        .sandbox
        .program(machine.ork.to_str().unwrap(), &["setup"])
        .env("KIRO_HOME", &custom)
        .run();
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(custom.join("hooks/ork.json").is_file());
    assert!(
        !machine
            .sandbox
            .user_home()
            .join(".kiro/hooks/ork.json")
            .exists()
    );
}

#[test]
fn a_foreign_ork_hook_file_is_left_alone_and_reported() {
    let machine = KiroMachine::new();
    let hooks_dir = machine.sandbox.user_home().join(".kiro/hooks");
    fs::create_dir_all(&hooks_dir).unwrap();
    let foreign = hooks_dir.join("ork.json");
    let content = "{\"version\":\"v1\",\"hooks\":[{\"name\":\"mine\",\"trigger\":\"Stop\",\
                   \"action\":{\"type\":\"command\",\"command\":\"my-hook\"}}]}\n";
    fs::write(&foreign, content).unwrap();

    for flag in [&["--check"][..], &[]] {
        let run = machine.setup(flag);
        assert_eq!(run.code, Some(1), "{}", run.stdout);
        assert!(
            run.stdout
                .contains("another hook file uses the name `ork` and was left alone"),
            "{}",
            run.stdout
        );
    }
    assert_eq!(fs::read_to_string(&foreign).unwrap(), content);

    let remove = machine.setup(&["--remove"]);
    assert_eq!(remove.code, Some(0), "{}", remove.stdout);
    assert_eq!(fs::read_to_string(&foreign).unwrap(), content);
}

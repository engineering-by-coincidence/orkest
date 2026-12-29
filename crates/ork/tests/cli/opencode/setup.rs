//! ork setup for `OpenCode`: plugin folder install, check, remove, XDG/env paths, and foreign folders.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::support::{Run, Sandbox};

struct OpenCodeMachine {
    sandbox: Sandbox,
    ork: PathBuf,
}

impl OpenCodeMachine {
    fn new() -> Self {
        let sandbox = Sandbox::new();
        let ork = sandbox.path("bin/ork");
        symlink(env!("CARGO_BIN_EXE_ork"), &ork).expect("ork symlink can be created");
        fs::create_dir_all(sandbox.user_home().join(".config/opencode"))
            .expect("opencode config directory can be created");
        Self { sandbox, ork }
    }

    fn setup(&self, args: &[&str]) -> Run {
        let all = [&["setup"], args].concat();
        let path = self.ork.to_str().expect("the ork path is UTF-8");
        self.sandbox.program(path, &all).run()
    }
}

#[test]
fn disabled_setup_skips_opencode_but_removal_still_works() {
    let machine = OpenCodeMachine::new();
    let sandbox = &machine.sandbox;
    let plugin = sandbox.user_home().join(".config/opencode/plugins/ork");
    super::disabled::disable(sandbox);
    let install = machine.setup(&["--json"]);
    assert_eq!(install.code, Some(0), "{}", install.stderr);
    let report: Value = serde_json::from_str(&install.stdout).unwrap();
    assert_eq!(report["parts"][0]["state"], "disabled");
    assert_eq!(report["parts"][0]["changed"], false);
    assert!(!plugin.exists());
    let check = machine.setup(&["--check"]);
    assert_eq!(check.code, Some(0));
    assert!(check.stdout.contains("disabled"), "{}", check.stdout);

    let elsewhere = sandbox
        .program(machine.ork.to_str().unwrap(), &["setup"])
        .env("ORK_HOME", sandbox.path("different"))
        .run();
    assert_eq!(elsewhere.code, Some(0), "{}", elsewhere.stderr);
    let config = plugin.join("ork.json");
    let old = r#"{"ork":"/old/ork"}"#;
    fs::write(&config, old).unwrap();
    assert_eq!(machine.setup(&[]).code, Some(0));
    assert_eq!(fs::read_to_string(&config).unwrap(), old);
    assert_eq!(machine.setup(&["--remove"]).code, Some(0));
    assert!(!plugin.exists());
    assert!(sandbox.ork_home().join("disable-opencode").is_file());
}

#[test]
fn setup_installs_and_reports_only_hooks_without_touching_settings() {
    let machine = OpenCodeMachine::new();
    let oc_home = machine.sandbox.user_home().join(".config/opencode");
    for untouched in ["opencode.json", "opencode.jsonc", "cli.json"] {
        fs::write(oc_home.join(untouched), "{\"untouched\":true}\n").unwrap();
    }

    let before = machine.setup(&["--check"]);
    assert_eq!(before.code, Some(1));
    assert!(before.stdout.contains("opencode"), "{}", before.stdout);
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
                "harness": "opencode",
                "home": oc_home,
                "part": "hooks",
                "state": "installed",
                "changed": true,
                "problem": null,
            }]
        })
    );

    let plugin = oc_home.join("plugins/ork");
    let pkg: Value =
        serde_json::from_str(&fs::read_to_string(plugin.join("package.json")).unwrap()).unwrap();
    assert_eq!(pkg["exports"]["./server"], "./server.js");
    assert_eq!(pkg["exports"]["./tui"], "./tui.js");
    let cfg: Value =
        serde_json::from_str(&fs::read_to_string(plugin.join("ork.json")).unwrap()).unwrap();
    assert_eq!(cfg, json!({ "ork": machine.ork }));
    assert!(
        ["ork.js", "server.js", "tui.js"]
            .iter()
            .all(|js| plugin.join(js).is_file())
    );
    assert!(
        ["opencode.json", "opencode.jsonc", "cli.json"]
            .iter()
            .all(|f| fs::read_to_string(oc_home.join(f)).unwrap() == "{\"untouched\":true}\n")
    );
}

#[test]
fn setup_check_idempotence_outdated_detection_and_remove_work() {
    let machine = OpenCodeMachine::new();
    let oc_home = machine.sandbox.user_home().join(".config/opencode");
    fs::write(oc_home.join("opencode.json"), "{}\n").unwrap();
    assert_eq!(machine.setup(&[]).code, Some(0));

    let plugin = oc_home.join("plugins/ork");
    let mtime = fs::metadata(plugin.join("ork.json"))
        .unwrap()
        .modified()
        .unwrap();
    let again = machine.setup(&["--json"]);
    assert_eq!(again.code, Some(0));
    let parsed: Value = serde_json::from_str(&again.stdout).unwrap();
    assert_eq!(parsed["parts"][0]["changed"], false);
    assert_eq!(
        fs::metadata(plugin.join("ork.json"))
            .unwrap()
            .modified()
            .unwrap(),
        mtime
    );
    assert_eq!(machine.setup(&["--check"]).code, Some(0));

    fs::write(plugin.join("ork.json"), "{\"ork\":\"/old/ork\"}\n").unwrap();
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
    assert!(!plugin.exists());
    assert_eq!(
        fs::read_to_string(oc_home.join("opencode.json")).unwrap(),
        "{}\n"
    );
}

#[test]
fn setup_respects_xdg_config_home_and_opencode_config_dir() {
    let machine = OpenCodeMachine::new();
    let xdg = machine.sandbox.path("xdg");
    let custom = machine.sandbox.path("custom-opencode");
    fs::create_dir_all(xdg.join("opencode")).unwrap();
    fs::create_dir_all(&custom).unwrap();

    let run_xdg = machine
        .sandbox
        .program(machine.ork.to_str().unwrap(), &["setup"])
        .env("XDG_CONFIG_HOME", &xdg)
        .run();
    assert_eq!(run_xdg.code, Some(0), "{}", run_xdg.stderr);
    assert!(xdg.join("opencode/plugins/ork/ork.json").is_file());
    assert!(
        !machine
            .sandbox
            .user_home()
            .join(".config/opencode/plugins/ork")
            .exists()
    );

    let run_custom = machine
        .sandbox
        .program(machine.ork.to_str().unwrap(), &["setup"])
        .env("XDG_CONFIG_HOME", &xdg)
        .env("OPENCODE_CONFIG_DIR", &custom)
        .run();
    assert_eq!(run_custom.code, Some(0), "{}", run_custom.stderr);
    assert!(custom.join("plugins/ork/ork.json").is_file());
}

#[test]
fn a_foreign_ork_plugin_folder_is_left_alone_and_reported() {
    let machine = OpenCodeMachine::new();
    let foreign = machine
        .sandbox
        .user_home()
        .join(".config/opencode/plugins/ork");
    fs::create_dir_all(&foreign).unwrap();
    fs::write(foreign.join("index.js"), "export default { id: 'mine' };\n").unwrap();

    for flag in [&["--check"][..], &[]] {
        let run = machine.setup(flag);
        assert_eq!(run.code, Some(1), "{}", run.stdout);
        assert!(
            run.stdout
                .contains("another plugin uses the name `ork` and was left alone"),
            "{}",
            run.stdout
        );
    }
    assert_eq!(
        fs::read_to_string(foreign.join("index.js")).unwrap(),
        "export default { id: 'mine' };\n"
    );
    assert!(!foreign.join("ork.json").exists());

    // --remove leaves the foreign folder untouched and succeeds.
    let remove = machine.setup(&["--remove"]);
    assert_eq!(remove.code, Some(0), "{}", remove.stdout);
    assert!(foreign.join("index.js").is_file());
}

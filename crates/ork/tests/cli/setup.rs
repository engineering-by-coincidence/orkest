//! ork setup, with homes as the harnesses leave them.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::support::{Run, Sandbox};

/// Another program's hook, which must stay as it is.
const OTHER: &str = r#"{ "matcher": "*", "hooks": [{ "type": "command", "command": "other" }] }"#;

/// A settings file in an unusual style. The groups before a tool call go where the name is.
const SETTINGS: &str = r#"{
    "z": [1.0, "\u00e9"],
    "hooks": {
        "Stop": [],
        "PreToolUse": [
            GROUPS
        ]
    },
    "a": { "b": 1e2 }
}"#;

/// A user's home with the three harnesses and ork on the PATH.
struct Machine {
    sandbox: Sandbox,
    ork: PathBuf,
}

impl Machine {
    fn new() -> Self {
        let sandbox = Sandbox::new();
        let ork = sandbox.path("bin/ork2");
        symlink(env!("CARGO_BIN_EXE_ork"), &ork).expect("ork can be installed");
        let machine = Self { sandbox, ork };
        machine.write(".claude/settings.json", "{}");
        machine.write(".codex/hooks.json", "{}");
        machine.write(".gemini/config/hooks.json", "{}");
        machine.codex(true, "trusted");
        machine
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.path(file);
        fs::create_dir_all(path.parent().expect("a file has a directory"))
            .expect("the directory can be created");
        fs::write(path, text).expect("the file can be written");
    }

    /// Puts a Codex on the PATH that lists the hook and says this about it.
    fn codex(&self, enabled: bool, trust: &str) {
        let hook = json!({
            "command": self.command("codex"),
            "enabled": enabled,
            "trustStatus": trust,
        });
        let answer = json!({ "id": 2, "result": { "data": [{ "hooks": [hook] }] } });
        let script = r#"#!/bin/sh
[ "$*" = 'app-server --stdio' ] && [ "$CODEX_HOME" = 'HOME' ] || exit 1
while read -r line; do
    case "$line" in
    *'"initialize"'*) echo '{"id":1,"result":{}}' ;;
    *'"hooks/list"'*) echo 'ANSWER' ;;
    esac
done
"#;
        let home = self.path(".codex").display().to_string();
        let script = script.replace("HOME'", &format!("{home}'"));
        let codex = self.sandbox.path("bin/codex");
        fs::write(&codex, script.replace("ANSWER", &answer.to_string()))
            .expect("the script can be written");
        fs::set_permissions(&codex, PermissionsExt::from_mode(0o755))
            .expect("the script can be made executable");
    }

    fn path(&self, file: &str) -> PathBuf {
        self.sandbox.user_home().join(file)
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.path(file)).expect("the file is readable")
    }

    fn json(&self, file: &str) -> Value {
        serde_json::from_str(&self.read(file)).expect("the file is JSON")
    }

    fn setup(&self, arguments: &[&str]) -> Run {
        let arguments = [&["setup"], arguments].concat();
        let ork = self.ork.to_str().expect("the path is UTF-8");
        self.sandbox.program(ork, &arguments).run()
    }

    /// What a harness has to run to call ork.
    fn command(&self, harness: &str) -> String {
        format!("{} hook {harness}", self.ork.display())
    }
}

#[test]
fn every_harness_gets_a_hook_that_works() {
    let machine = Machine::new();
    machine.write(".claude-work/.claude.json", "{}");
    machine.write(".claude-notes/settings.json", "{}");
    let run = machine.setup(&[]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);

    let group = |matcher: &str, harness: &str| {
        let command = machine.command(harness);
        let hook = json!({ "type": "command", "command": command, "timeout": 10 });
        json!({ "PreToolUse": [{ "matcher": matcher, "hooks": [hook] }] })
    };
    let claude = json!({ "hooks": group("Bash", "claude-code") });
    assert_eq!(machine.json(".claude/settings.json"), claude);
    assert_eq!(machine.json(".claude-work/settings.json"), claude);
    assert_eq!(
        machine.json(".codex/hooks.json"),
        json!({ "hooks": group("Bash", "codex") })
    );
    assert_eq!(
        machine.json(".gemini/config/hooks.json"),
        json!({ "ork": group("run_command", "antigravity") })
    );
    // Another program's directory: Claude Code has left nothing in it.
    assert_eq!(machine.read(".claude-notes/settings.json"), "{}");

    // The harness runs the command as it is in the file.
    let command = claude.pointer("/hooks/PreToolUse/0/hooks/0/command");
    let event = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": { "command": "yarn test" },
    });
    let hook = machine
        .sandbox
        .program("/bin/sh", &["-c", command.unwrap().as_str().unwrap()])
        .input(&event.to_string())
        .run();
    let expected = "`ork2 gate -- yarn test`";
    assert!(hook.stdout.contains(expected), "{}", hook.stdout);
}

#[test]
fn the_report_names_each_home() {
    let machine = Machine::new();
    let run = machine.setup(&["--json"]);
    let row = |harness: &str, home: &str| {
        json!({
            "harness": harness,
            "home": machine.path(home),
            "hook": "installed",
            "changed": true,
            "problem": null,
        })
    };
    let report: Value = serde_json::from_str(&run.stdout).unwrap();
    let rows = [
        row("claude-code", ".claude"),
        row("codex", ".codex"),
        row("antigravity", ".gemini/config"),
    ];
    assert_eq!(report, json!({ "harnesses": rows }));

    let home = machine.sandbox.user_home().display().to_string();
    let lines = [
        format!("claude-code  {home}/.claude         installed\n"),
        format!("codex        {home}/.codex          installed\n"),
        format!("antigravity  {home}/.gemini/config  installed\n"),
    ];
    assert_eq!(machine.setup(&["--check"]).stdout, lines.concat());
}

#[test]
fn the_rest_of_a_file_stays_as_it_was() {
    let machine = Machine::new();
    let before = SETTINGS.replace("GROUPS", OTHER);
    // People keep such files in a directory of their own and link to them.
    machine.write("dotfiles/settings.json", &before);
    let file = machine.path("dotfiles/settings.json");
    fs::set_permissions(&file, PermissionsExt::from_mode(0o664)).unwrap();
    let link = machine.path(".claude/settings.json");
    fs::remove_file(&link).unwrap();
    symlink(&file, &link).unwrap();

    assert_eq!(machine.setup(&[]).code, Some(0));
    let group = r#"{
                "matcher": "Bash",
                "hooks": [
                    {
                        "type": "command",
                        "command": "COMMAND",
                        "timeout": 10
                    }
                ]
            }"#;
    let group = group.replace("COMMAND", &machine.command("claude-code"));
    let after = format!("{OTHER},\n            {group}");
    assert_eq!(
        machine.read("dotfiles/settings.json"),
        SETTINGS.replace("GROUPS", &after)
    );
    assert!(link.is_symlink());
    let mode = fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o664);

    assert_eq!(machine.setup(&["--remove"]).code, Some(0));
    assert_eq!(machine.read("dotfiles/settings.json"), before);
    let files = fs::read_dir(machine.path("dotfiles")).unwrap().count();
    assert_eq!(files, 1, "a temporary file is left");
}

#[test]
fn a_second_setup_writes_nothing() {
    let machine = Machine::new();
    assert_eq!(machine.setup(&[]).code, Some(0));
    let written = |file: &str| {
        let file = fs::metadata(machine.path(file)).unwrap();
        file.modified().unwrap()
    };
    let files = [
        ".claude/settings.json", ".codex/hooks.json", ".gemini/config/hooks.json",
    ];
    let before = files.map(written);
    let run = machine.setup(&["--json"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!run.stdout.contains("true"), "{}", run.stdout);
    assert_eq!(files.map(written), before);
}

#[test]
fn the_previous_gate_goes_when_this_one_comes() {
    let machine = Machine::new();
    let gate = r#"{ "matcher": "Bash", "hooks": [{ "command": "/cache/ork-fast gate-hook --harness x" }] }"#;
    let hooks = format!(r#"{{ "hooks": {{ "PreToolUse": [{gate}, {OTHER}] }} }}"#);
    machine.write(".claude/settings.json", &hooks);
    machine.write(".codex/hooks.json", &hooks);
    let by_name = r#"{ "agent-gate": { "PreToolUse": [GATE] }, "other": { "Stop": [OTHER] } }"#;
    let by_name = by_name.replace("GATE", gate).replace("OTHER", OTHER);
    machine.write(".gemini/config/hooks.json", &by_name);
    assert_eq!(machine.setup(&["--check"]).code, Some(1));
    assert_eq!(machine.setup(&[]).code, Some(0));

    let other: Value = serde_json::from_str(OTHER).unwrap();
    for (file, harness) in [
        (".claude/settings.json", "claude-code"),
        (".codex/hooks.json", "codex"),
    ] {
        let file = machine.json(file);
        let groups = file.pointer("/hooks/PreToolUse").unwrap();
        assert_eq!(groups[0]["hooks"][0]["command"], machine.command(harness));
        assert_eq!(groups[1], other);
        assert_eq!(groups.as_array().unwrap().len(), 2);
    }
    let antigravity = machine.json(".gemini/config/hooks.json");
    let names: Vec<_> = antigravity.as_object().unwrap().keys().collect();
    assert_eq!(names, ["ork", "other"]);
}

#[test]
fn a_check_changes_nothing_and_fails_until_every_hook_is_there() {
    let machine = Machine::new();
    let check = machine.setup(&["--check"]);
    assert_eq!(check.code, Some(1), "{}", check.stderr);
    let missing = check.stdout.matches("not installed").count();
    assert_eq!(missing, 3, "{}", check.stdout);
    assert_eq!(machine.read(".claude/settings.json"), "{}");
    assert!(!machine.sandbox.ork_home().exists());

    assert_eq!(machine.setup(&[]).code, Some(0));
    assert_eq!(machine.setup(&["--check"]).code, Some(0));
    let older = machine.read(".claude/settings.json").replace("10", "5");
    machine.write(".claude/settings.json", &older);
    let check = machine.setup(&["--check"]);
    assert_eq!(check.code, Some(1), "{}", check.stderr);
    let outdated = check.stdout.matches("out of date").count();
    assert_eq!(outdated, 1, "{}", check.stdout);
}

#[test]
fn a_hook_that_codex_does_not_trust_is_reported() {
    let machine = Machine::new();
    for (status, problem) in [
        ("untrusted", "until you trust it"),
        ("modified", "until you trust it"),
        ("something new", "could not be asked"),
    ] {
        machine.codex(true, status);
        let (setup, check) = (machine.setup(&[]), machine.setup(&["--check"]));
        assert_eq!((setup.code, check.code), (Some(0), Some(1)), "{status}");
        for run in [setup, check] {
            assert!(run.stdout.contains(problem), "{status}: {}", run.stdout);
        }
    }
    fs::write(machine.sandbox.path("bin/codex"), "#!/bin/sh\nexit 1\n").unwrap();
    let check = machine.setup(&["--check"]).stdout;
    assert!(check.contains("could not be asked"), "{check}");
}

#[test]
fn a_hook_that_is_switched_off_is_reported() {
    let machine = Machine::new();
    machine.write(".claude/settings.json", r#"{ "disableAllHooks": true }"#);
    machine.write(
        ".gemini/config/hooks.json",
        r#"{ "ork": { "enabled": false } }"#,
    );
    machine.codex(false, "trusted");
    let (setup, check) = (machine.setup(&[]), machine.setup(&["--check"]));
    assert_eq!((setup.code, check.code), (Some(0), Some(1)));
    for run in [setup, check] {
        let off = run.stdout.matches("switched off").count();
        assert_eq!(off, 3, "{}", run.stdout);
    }
    let settings = machine.json(".claude/settings.json");
    assert_eq!(settings["disableAllHooks"], true);
}

#[test]
fn a_link_that_leads_nowhere_is_left_alone() {
    let machine = Machine::new();
    let link = machine.path(".claude/settings.json");
    fs::remove_file(&link).unwrap();
    symlink(machine.path("dotfiles/settings.json"), &link).unwrap();
    let run = machine.setup(&[]);
    assert_eq!(run.code, Some(1), "{}", run.stdout);
    assert_eq!(run.stdout.matches("failed: ").count(), 1, "{}", run.stdout);
    assert!(link.is_symlink());
}

#[test]
fn a_file_that_nobody_may_write_is_left_alone() {
    let machine = Machine::new();
    let file = machine.path(".claude/settings.json");
    fs::set_permissions(&file, PermissionsExt::from_mode(0o400)).unwrap();
    let run = machine.setup(&[]);
    assert_eq!(run.code, Some(1), "{}", run.stdout);
    assert_eq!(run.stdout.matches("failed: ").count(), 1, "{}", run.stdout);
    assert_eq!(machine.read(".claude/settings.json"), "{}");
}

#[test]
fn a_file_that_makes_no_sense_is_left_alone() {
    let machine = Machine::new();
    let (broken, strange) = (r#"{ "hooks": [ }"#, r#"{ "hooks": [] }"#);
    machine.write(".claude/settings.json", broken);
    machine.write(".codex/hooks.json", strange);
    let run = machine.setup(&[]);
    assert_eq!(run.code, Some(1), "{}", run.stdout);
    assert_eq!(run.stdout.matches("failed: ").count(), 2, "{}", run.stdout);
    assert_eq!(machine.read(".claude/settings.json"), broken);
    assert_eq!(machine.read(".codex/hooks.json"), strange);
    let antigravity = machine.read(".gemini/config/hooks.json");
    assert!(antigravity.contains("hook antigravity"), "{antigravity}");
}

#[test]
fn only_a_program_on_the_path_can_be_installed() {
    let machine = Machine::new();
    let missing = machine.sandbox.ork(&["setup"]);
    symlink("/bin/echo", machine.sandbox.path("bin/ork")).unwrap();
    let another = machine.sandbox.ork(&["setup"]);
    for run in [missing, another] {
        assert_eq!(run.code, Some(1), "{}", run.stdout);
        assert!(run.stderr.contains("`ork`"), "{}", run.stderr);
    }
    assert_eq!(machine.read(".claude/settings.json"), "{}");
}

#[test]
fn a_machine_without_a_harness_is_an_error() {
    let sandbox = Sandbox::new();
    symlink(env!("CARGO_BIN_EXE_ork"), sandbox.path("bin/ork")).unwrap();
    let run = sandbox.ork(&["setup"]);
    assert_eq!(run.code, Some(1));
    assert_eq!(run.stderr, "error: found no harness on this machine\n");
}

#[test]
fn the_homes_that_variables_name_are_set_up_too() {
    let sandbox = Sandbox::new();
    symlink(env!("CARGO_BIN_EXE_ork"), sandbox.path("bin/ork")).unwrap();
    let home = sandbox.path("work-account");
    fs::create_dir(&home).unwrap();
    let names = ["CLAUDE_CONFIG_DIR", "CODEX_HOME"].map(|name| (name, home.as_os_str()));
    let run = sandbox.ork_with(&["setup"], &names);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(home.join("settings.json").is_file());
    assert!(home.join("hooks.json").is_file());
}

#[test]
fn the_gate_is_ready_for_a_sandbox_that_cannot_create_it() {
    let machine = Machine::new();
    assert_eq!(machine.setup(&[]).code, Some(0));
    assert!(machine.sandbox.ork_home().join("gate/lock").is_file());
}

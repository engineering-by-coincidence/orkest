//! ork setup, with homes as the harnesses leave them.

mod servers;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::support::{Invocation, Run, Sandbox};

/// Another program's hook, which must stay as it is.
const OTHER: &str = r#"{ "matcher": "*", "hooks": [{ "type": "command", "command": "other" }] }"#;

/// A settings file in an unusual style. Groups of hooks go where that name is.
const SETTINGS: &str = r#"{
    "z": [1.0, "\u00e9"],
    "hooks": {
        "Stop": [
            GROUPS
        ],
        "PreToolUse": [
            GROUPS
        ]
    },
    "a": { "b": 1e2 }
}"#;

/// A Codex that lists hooks of ork and has the servers in a file. It notes how it should change them.
const CODEX: &str = r#"[ "$CODEX_HOME $*" = 'HOME app-server --stdio' ] || exit 1
while read -r line; do
    case "$line" in
    *'"initialize"'*) echo '{"id":1,"result":{}}' ;;
    *'"hooks/list"'*) echo 'HOOKS' ;;
    *'"config/read"'*)
        servers=$(/bin/cat "$CODEX_HOME/servers.json")
        echo "{\"id\":2,\"result\":{\"config\":{\"mcp_servers\":$servers}}}" ;;
    *'"config/batchWrite"'*)
        echo "$line" > "$CODEX_HOME/request.json"
        echo '{"id":3,"result":{"status":"ok"}}' ;;
    esac
done
"#;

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
        machine.write(".codex/servers.json", "{}");
        machine.write(".gemini/config/hooks.json", "{}");
        machine.codex(true, &["trusted"; 10]);
        machine
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.path(file);
        fs::create_dir_all(path.parent().expect("a file has a directory"))
            .expect("the directory can be created");
        fs::write(path, text).expect("the file can be written");
    }

    /// Puts a Codex on the PATH that lists hooks of ork and says this about each.
    fn codex(&self, enabled: bool, trust: &[&str]) {
        let hook = |trust: &&str| {
            json!({
                "command": self.command("codex"),
                "enabled": enabled,
                "trustStatus": trust,
            })
        };
        let hooks: Vec<_> = trust.iter().map(hook).collect();
        let answer = json!({ "id": 2, "result": { "data": [{ "hooks": hooks }] } });
        let home = self.path(".codex").display().to_string();
        let script = CODEX.replace("'HOME ", &format!("'{home} "));
        let script = script.replace("HOOKS", &answer.to_string());
        self.sandbox.script("bin/codex", &script);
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
        let run = self.prepare(arguments).run();
        self.edit_servers();
        run
    }

    /// The command before it runs, for a test that sets a variable.
    fn prepare(&self, arguments: &[&str]) -> Invocation {
        let arguments = [&["setup"], arguments].concat();
        let ork = self.ork.to_str().expect("the path is UTF-8");
        self.sandbox.program(ork, &arguments)
    }

    /// Changes the servers of Codex in the way that it was asked for, if it was.
    fn edit_servers(&self) {
        let request = ".codex/request.json";
        if !self.path(request).exists() {
            return;
        }
        let asked = self.json(request);
        fs::remove_file(self.path(request)).expect("the request can be removed");
        let mut settings = json!({ "mcp_servers": self.json(".codex/servers.json") });
        let edits = asked.pointer("/params/edits").and_then(Value::as_array);
        for edit in edits.expect("there are edits") {
            assert_eq!(edit["mergeStrategy"], "replace");
            let path = edit["keyPath"].as_str().expect("an edit has a path");
            let (parent, name) = path.rsplit_once('.').expect("the servers are in a table");
            let parent = parent
                .split('.')
                .fold(&mut settings, |it, name| &mut it[name]);
            parent[name] = edit["value"].clone();
            let entries = parent.as_object_mut().expect("an entry has a parent");
            entries.retain(|_, value| !value.is_null());
        }
        let servers = settings.get("mcp_servers").expect("the table stays");
        self.write(".codex/servers.json", &servers.to_string());
    }

    /// What a harness has to run to call ork.
    fn command(&self, harness: &str) -> String {
        format!("exec {} hook {harness}", self.ork.display())
    }

    /// Calls ork as a harness does, with a command from its file.
    fn call(&self, command: Option<&Value>, event: &Value) -> Run {
        let command = command.and_then(Value::as_str);
        let command = command.expect("the file has a command there");
        // Not every shell becomes the last command of its line. With one more, none of them does.
        let line = format!("{command}; true");
        let shell = self.sandbox.program("/bin/sh", &["-c", &line]);
        shell.input(&event.to_string()).run()
    }
}

#[test]
fn every_harness_gets_hooks_that_work() {
    let machine = Machine::new();
    machine.write(".claude-work/.claude.json", "{}");
    machine.write(".claude-notes/settings.json", "{}");
    let run = machine.setup(&[]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);

    let hook = |harness: &str, timeout: u32| {
        let command = machine.command(harness);
        json!({ "type": "command", "command": command, "timeout": timeout })
    };
    let group = |harness: &str, timeout: u32| json!([{ "hooks": [hook(harness, timeout)] }]);
    // Claude Code has refused a command when its hook ran out of time.
    let shell = |matcher: &str, harness: &str| json!([{ "matcher": matcher, "hooks": [hook(harness, 60)] }]);
    let claude = json!({ "hooks": {
        "PreToolUse": shell("Bash", "claude-code"),
        "PermissionRequest": group("claude-code", 10),
        "PostToolUse": group("claude-code", 10),
        "PostToolUseFailure": group("claude-code", 10),
        "SubagentStart": group("claude-code", 10),
        "SubagentStop": group("claude-code", 10),
        "SessionStart": group("claude-code", 10),
        "UserPromptSubmit": group("claude-code", 10),
        "Stop": group("claude-code", 10),
        "StopFailure": group("claude-code", 10),
        "Interrupt": group("claude-code", 10),
        "SessionEnd": group("claude-code", 10),
    } });
    assert_eq!(machine.json(".claude/settings.json"), claude);
    assert_eq!(machine.json(".claude-work/settings.json"), claude);
    let codex = json!({ "hooks": {
        "PreToolUse": shell("Bash|request_user_input", "codex"),
        "PermissionRequest": group("codex", 10),
        "PostToolUse": group("codex", 10),
        "SubagentStart": group("codex", 10),
        "SubagentStop": group("codex", 10),
        "SessionStart": group("codex", 10),
        "UserPromptSubmit": group("codex", 10),
        "Stop": group("codex", 10),
        // Codex allows no more for these two.
        "Interrupt": group("codex", 3),
        "SessionEnd": group("codex", 3),
    } });
    assert_eq!(machine.json(".codex/hooks.json"), codex);
    let antigravity = json!({ "ork": {
        "PreToolUse": shell("run_command|ask_question", "antigravity"),
        "PreInvocation": [hook("antigravity", 10)],
        "Stop": [hook("antigravity", 10)],
    } });
    assert_eq!(machine.json(".gemini/config/hooks.json"), antigravity);
    // Another program's directory: Claude Code has left nothing in it.
    assert_eq!(machine.read(".claude-notes/settings.json"), "{}");

    let event = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": { "command": "yarn test" },
    });
    let command = claude.pointer("/hooks/PreToolUse/0/hooks/0/command");
    let refusal = machine.call(command, &event).stdout;
    assert!(refusal.contains("`ork2 gate -- yarn test`"), "{refusal}");

    let prompt = json!({ "hook_event_name": "UserPromptSubmit", "session_id": "a", "cwd": "/" });
    let command = codex.pointer("/hooks/UserPromptSubmit/0/hooks/0/command");
    assert_eq!(machine.call(command, &prompt).code, Some(0));
    let call = json!({ "hookEventName": "PreInvocation", "conversationId": "b", "cwd": "/" });
    let command = antigravity.pointer("/ork/PreInvocation/0/command");
    assert_eq!(machine.call(command, &call).code, Some(0));
    let status = machine.sandbox.ork(&["status"]).stdout;
    assert_eq!(status.matches("  working ").count(), 2, "{status}");
}

#[test]
fn the_report_names_each_home() {
    let machine = Machine::new();
    let run = machine.setup(&["--json"]);
    let row = |harness: &str, home: &str, part: &str| {
        json!({
            "harness": harness,
            "home": machine.path(home),
            "part": part,
            "state": "installed",
            "changed": true,
            "problem": null,
        })
    };
    let report: Value = serde_json::from_str(&run.stdout).unwrap();
    let homes = [
        ("claude-code", ".claude"),
        ("codex", ".codex"),
        ("antigravity", ".gemini/config"),
    ];
    let rows = |(harness, home)| ["hooks", "server"].map(|part| row(harness, home, part));
    let rows: Vec<_> = homes.into_iter().flat_map(rows).collect();
    assert_eq!(report, json!({ "parts": rows }));

    let home = machine.sandbox.user_home().display().to_string();
    let lines = [
        format!("claude-code  {home}/.claude         hooks   installed\n"),
        format!("claude-code  {home}/.claude         server  installed\n"),
        format!("codex        {home}/.codex          hooks   installed\n"),
        format!("codex        {home}/.codex          server  installed\n"),
        format!("antigravity  {home}/.gemini/config  hooks   installed\n"),
        format!("antigravity  {home}/.gemini/config  server  installed\n"),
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
    let shell = group.replace("\"timeout\": 10", "\"timeout\": 60");
    let group = group.replace("\n                \"matcher\": \"Bash\",", "");
    let new = [
        "PermissionRequest", "PostToolUse", "PostToolUseFailure", "SubagentStart", "SubagentStop",
        "SessionStart", "UserPromptSubmit", "StopFailure", "Interrupt", "SessionEnd",
    ];
    let new = new.map(|event| format!(",\n        \"{event}\": [\n            {group}\n        ]"));
    let after = SETTINGS
        .replacen("GROUPS", &format!("{OTHER},\n            {group}"), 1)
        .replacen("GROUPS", &format!("{OTHER},\n            {shell}"), 1)
        .replace("]\n    },", &format!("]{}\n    }},", new.concat()));
    assert_eq!(machine.read("dotfiles/settings.json"), after);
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
        ".claude/settings.json",
        ".claude.json",
        ".codex/hooks.json",
        ".codex/servers.json",
        ".gemini/config/hooks.json",
        ".gemini/config/mcp_config.json",
    ];
    let before = files.map(written);
    let run = machine.setup(&["--json"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!run.stdout.contains("true"), "{}", run.stdout);
    assert_eq!(files.map(written), before);
}

#[test]
fn a_check_changes_nothing_and_fails_until_every_part_is_there() {
    let machine = Machine::new();
    let check = machine.setup(&["--check"]);
    assert_eq!(check.code, Some(1), "{}", check.stderr);
    let missing = check.stdout.matches("not installed").count();
    assert_eq!(missing, 6, "{}", check.stdout);
    assert_eq!(machine.read(".claude/settings.json"), "{}");
    assert!(!machine.path(".claude.json").exists());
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
    let good = "trusted";
    for (status, problem) in [
        (&["untrusted"; 5][..], "until you trust it"),
        (&[good, good, good, good, "modified"], "until you trust it"),
        (&[good, good, good, good], "switched off"),
        (&["something new"; 5], "could not be asked"),
    ] {
        machine.codex(true, status);
        let (setup, check) = (machine.setup(&[]), machine.setup(&["--check"]));
        assert_eq!((setup.code, check.code), (Some(0), Some(1)), "{status:?}");
        for run in [setup, check] {
            assert!(run.stdout.contains(problem), "{status:?}: {}", run.stdout);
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
    machine.codex(false, &["trusted"; 5]);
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
    // There is no Codex here that could put the server in.
    assert_eq!(run.stdout.matches("failed").count(), 1, "{}", run.stdout);
    for file in ["settings.json", ".claude.json", "hooks.json"] {
        assert!(home.join(file).is_file(), "{file}");
    }
}

#[test]
fn the_gate_is_ready_for_a_sandbox_that_cannot_create_it() {
    let machine = Machine::new();
    assert_eq!(machine.setup(&[]).code, Some(0));
    assert!(machine.sandbox.ork_home().join("gate/lock").is_file());
}

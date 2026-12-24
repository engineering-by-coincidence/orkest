//! Simulated `ork setup`, `herdr plugin unlink`, `ork update disable`, `launchctl` and adapter
//! scripts for end-to-end made-up home tests.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use super::tests_fixture::write_mode;
use crate::install::RunMode;
use crate::process::CmdError;

pub(super) struct MockHost {
    daemon_alive: Cell<bool>,
    setup_installed: Cell<bool>,
    loaded_agents: RefCell<BTreeSet<String>>,
    /// Unloaded services that launchd still lists, and for how many questions.
    ending_agents: RefCell<BTreeMap<String, u32>>,
    pub(super) calls: RefCell<Vec<String>>,
}

impl MockHost {
    pub(super) fn new() -> Self {
        let loaded = [
            "gui/501/dev.loftshed.agent-mailbox",
            "gui/501/local.monitor.observer",
            "gui/501/local.monitor.bar",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        Self {
            daemon_alive: Cell::new(true),
            setup_installed: Cell::new(false),
            loaded_agents: RefCell::new(loaded),
            ending_agents: RefCell::new(BTreeMap::new()),
            calls: RefCell::new(Vec::new()),
        }
    }

    fn launchctl(&self, args: &[&str]) -> Result<String, CmdError> {
        let mut ending = self.ending_agents.borrow_mut();
        match args {
            ["bootout", target] if self.loaded_agents.borrow_mut().remove(*target) => {
                ending.insert((*target).to_owned(), 2);
                Ok(String::new())
            }
            ["bootout", _] => Err(CmdError::exited(3, "", "No such process")),
            ["print", target] => {
                let is_ending = ending.get_mut(*target).is_some_and(|left| {
                    *left = left.saturating_sub(1);
                    *left > 0
                });
                (is_ending || self.loaded_agents.borrow().contains(*target))
                    .then(|| "loaded\n".to_owned())
                    .ok_or_else(|| CmdError::exited(113, "", "Could not find service"))
            }
            _ => Ok(String::new()),
        }
    }

    pub(super) fn handle(
        &self,
        home: &Path,
        is_mac: bool,
        mode: RunMode,
        prog: &str,
        args: &[&str],
    ) -> Result<String, CmdError> {
        self.calls
            .borrow_mut()
            .push(format!("{prog} {}", args.join(" ")));
        if args == ["--version"] {
            return Ok("ork 0.1.0\n".to_owned());
        }
        if prog == "id" && args == ["-u"] {
            return Ok("501\n".to_owned());
        }
        if prog == "launchctl" {
            return self.launchctl(args);
        }
        if args == ["update", "disable", "--quiet"] {
            write_mode(
                home,
                ".config/orchestrate/config.json",
                r#"{"auto_update": false, "repo_policies": {"~/proj": []}}"#,
                0o600,
            );
            return Ok(String::new());
        }
        if prog == "herdr" && mode == RunMode::Capture {
            write_mode(
                home,
                ".config/herdr/plugins.json",
                r#"{"plugins": ["user.plugin"]}"#,
                0o644,
            );
            return Ok(String::new());
        }
        if args == ["setup", "--check"] {
            return self
                .setup_installed
                .get()
                .then(String::new)
                .ok_or_else(|| CmdError::exited(1, "not installed\n", ""));
        }
        if args == ["setup"] {
            simulate_ork_setup(home, true);
            self.setup_installed.set(true);
            return Ok(String::new());
        }
        if args == ["setup", "--remove"] {
            simulate_ork_setup(home, false);
            self.setup_installed.set(false);
            return Ok(String::new());
        }
        if prog == "sh" {
            simulate_adapter_script(home, is_mac, args);
            return Ok(String::new());
        }
        if prog == "ps" {
            return if self.daemon_alive.get() {
                Ok("python3 /opt/orkest/mailbox_daemon.py\n".to_owned())
            } else {
                Err(CmdError::exited(1, "", ""))
            };
        }
        if prog == "kill" {
            self.daemon_alive.set(false);
        }
        Ok(String::new())
    }
}

/// Mimics what the real `ork setup` (and `ork setup --remove`) writes to each harness file: takes
/// the previous hooks and `peer-mailbox` out and puts `ork` in (or takes `ork` out on `--remove`).
fn simulate_ork_setup(home: &Path, install: bool) {
    let claude_json = if install {
        "{\n  \"mcpServers\": {\n    \"github\": {\"command\": \"gh-mcp\"},\n    \"ork\": {\"command\": \"ork\"}\n  }\n}\n"
    } else {
        "{\n  \"mcpServers\": {\n    \"github\": {\"command\": \"gh-mcp\"}\n  }\n}\n"
    };
    write_mode(home, ".claude.json", claude_json, 0o600);

    let claude_settings = if install {
        "{\n  \"hooks\": {\"PreToolUse\": [{\"command\": \"exec ork hook claude-code\"}]},\n  \"permissions\": {\n    \"allow\": [\"Bash(git diff:*)\"],\n    \"ask\": []\n  }\n}\n"
    } else {
        "{\n  \"permissions\": {\n    \"allow\": [\"Bash(git diff:*)\"],\n    \"ask\": []\n  }\n}\n"
    };
    write_mode(home, ".claude/settings.json", claude_settings, 0o600);

    let codex_hooks = if install {
        "{\"hooks\": {\"PreToolUse\": [{\"command\": \"exec ork hook codex\"}]}}\n"
    } else {
        "{}\n"
    };
    write_mode(home, ".codex/hooks.json", codex_hooks, 0o600);

    let codex_toml = if install {
        "model = \"gpt-5\"\n\n[tui]\n\n[features]\nkeep_feat = true\n\n[mcp_servers.ork]\ncommand = \"ork\"\n"
    } else {
        "model = \"gpt-5\"\n\n[tui]\n\n[features]\nkeep_feat = true\n"
    };
    write_mode(home, ".codex/config.toml", codex_toml, 0o600);

    let gemini_hooks = if install {
        "{\"ork\": {\"Stop\": [{\"command\": \"exec ork hook antigravity\"}]}}\n"
    } else {
        "{}\n"
    };
    write_mode(home, ".gemini/config/hooks.json", gemini_hooks, 0o600);

    let gemini_mcp = if install {
        "{\"mcpServers\": {\"keep\": {\"command\": \"ok\"}, \"ork\": {\"command\": \"ork\"}}}\n"
    } else {
        "{\"mcpServers\": {\"keep\": {\"command\": \"ok\"}}}\n"
    };
    write_mode(home, ".gemini/config/mcp_config.json", gemini_mcp, 0o600);
}

fn simulate_adapter_script(home: &Path, is_mac: bool, args: &[&str]) {
    let remove = args.contains(&"--remove");
    match args.first().copied() {
        Some("adapters/herdr/install.sh") if remove => {
            let _ = fs::remove_file(home.join(".config/herdr-app/.ork-manifest"));
            let _ = fs::remove_dir_all(home.join(".config/herdr-app/mods/ork"));
        }
        Some("adapters/herdr/install.sh") => {
            write_mode(home, ".config/herdr-app/.ork-manifest", "manifest\n", 0o644);
            write_mode(
                home,
                ".config/herdr-app/mods/ork/index.js",
                "// ork mod\n",
                0o644,
            );
        }
        Some("adapters/macos/install.sh") if remove => {
            let _ = fs::remove_dir_all(home.join("Applications/Ork Quota.app"));
            let _ = fs::remove_file(home.join("Library/LaunchAgents/ork.quota-bar.plist"));
        }
        Some("adapters/macos/install.sh") if is_mac => {
            write_mode(
                home,
                "Applications/Ork Quota.app/Contents/Info.plist",
                "<plist><dict><key>CFBundleIdentifier</key><string>ork.quota-bar</string></dict></plist>",
                0o644,
            );
            write_mode(
                home,
                "Library/LaunchAgents/ork.quota-bar.plist",
                "<plist><dict><key>Label</key><string>ork.quota-bar</string></dict></plist>",
                0o644,
            );
        }
        Some("adapters/plasma/install.sh") if remove => {
            let _ = fs::remove_dir_all(home.join(".local/share/plasma/plasmoids/ork.quota"));
        }
        Some("adapters/plasma/install.sh") => {
            write_mode(
                home,
                ".local/share/plasma/plasmoids/ork.quota/metadata.json",
                "{\"KPlugin\": {\"Id\": \"ork.quota\"}}",
                0o644,
            );
        }
        _ => {}
    }
}

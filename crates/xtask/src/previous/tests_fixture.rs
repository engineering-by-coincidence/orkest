//! Populates a complete made-up macOS or Linux home with every row of the tables, lookalikes and
//! user files, and snapshots trees for whole-home comparison.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::time::SystemTime;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum EntryState {
    Dir(u32),
    Link(String),
    File { mode: u32, bytes: Vec<u8> },
}

pub(super) fn snapshot_tree(root: &Path) -> BTreeMap<String, EntryState> {
    snapshot_with_times(root)
        .into_iter()
        .map(|(k, (state, _))| (k, state))
        .collect()
}

pub(super) fn snapshot_with_times(
    root: &Path,
) -> BTreeMap<String, (EntryState, Option<SystemTime>)> {
    let mut map = BTreeMap::new();
    walk_snapshot(root, root, &mut map);
    map
}

fn walk_snapshot(
    root: &Path,
    cur: &Path,
    out: &mut BTreeMap<String, (EntryState, Option<SystemTime>)>,
) {
    let Ok(entries) = fs::read_dir(cur) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let rel = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let meta = fs::symlink_metadata(&path).unwrap();
        let mtime = meta.modified().ok();
        let mode = meta.permissions().mode() & 0o777;
        if meta.file_type().is_symlink() {
            let target = fs::read_link(&path).unwrap().to_string_lossy().into_owned();
            out.insert(rel, (EntryState::Link(target), None));
        } else if meta.file_type().is_dir() {
            out.insert(rel, (EntryState::Dir(mode), mtime));
            walk_snapshot(root, &path, out);
        } else {
            let bytes = fs::read(&path).unwrap();
            out.insert(rel, (EntryState::File { mode, bytes }, mtime));
        }
    }
}

pub(super) fn write_mode(home: &Path, rel: &str, content: &str, mode: u32) {
    let path = home.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&path, content).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
}

pub(super) fn populate_full_home(home: &Path, is_mac: bool) {
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    fs::create_dir_all(home.join(".agents/skills")).unwrap();

    populate_skills_and_commands(home);
    populate_tools_and_shell(home);
    populate_platform_displays(home, is_mac);
    populate_json_configs(home);
    populate_toml_and_hook_configs(home, is_mac);
    populate_herdr_desktop(home);
    populate_leftovers(home, is_mac);
}

fn populate_skills_and_commands(home: &Path) {
    for (name, target) in [
        ("orchestrate", "/opt/src/orkest/skills/orchestrate"),
        ("agent-executor", "/opt/agent-executor/skills/ae"),
        ("monitor", "/opt/local/share/monitor/skill"),
        ("ai-usage", "/opt/local/share/ai-usage/skill"),
    ] {
        symlink(target, home.join(".agents/skills").join(name)).unwrap();
    }
    for (name, marker) in [
        ("swarm", "Orkest swarm skill"),
        ("cleanup", "Calls run_agent.py cleanup"),
        ("side", "Uses ork-fast side"),
        ("update", "ORKEST updater"),
        ("chief", "orkest chief"),
    ] {
        write_mode(
            home,
            &format!(".agents/skills/{name}/SKILL.md"),
            marker,
            0o644,
        );
    }
    write_mode(home, ".agents/skills/swarm.mailbox-bak.17001", "old", 0o644);
    write_mode(
        home,
        ".agents/skills/my-skill/SKILL.md",
        "user skill",
        0o644,
    );

    for sh in [
        ".claude", ".claude-work", ".codex", ".codex-team", ".gemini/config",
        ".gemini/antigravity", ".gemini/antigravity-ide", ".config/opencode", ".kiro",
    ] {
        let sdir = home.join(sh).join("skills");
        fs::create_dir_all(&sdir).unwrap();
        symlink(
            home.join(".agents/skills/orchestrate"),
            sdir.join("orchestrate"),
        )
        .unwrap();
        symlink("/opt/claude-whisperer/skills/monitor", sdir.join("monitor")).unwrap();
        symlink(home.join(".agents/skills/swarm"), sdir.join("swarm")).unwrap();
        symlink(home.join(".agents/skills/my-skill"), sdir.join("my-skill")).unwrap();
    }
    write_mode(home, ".claude/skills/chief.mailbox-bak.42", "bak", 0o600);

    for cmd in [
        "account", "chief", "cleanup", "horde", "side", "swarm", "update",
    ] {
        write_mode(
            home,
            &format!(".claude/commands/{cmd}.md"),
            &format!("Invoke orkest {cmd}\n"),
            0o644,
        );
    }
    write_mode(
        home,
        ".claude/commands/swarm.md.mailbox-bak.88",
        "bak",
        0o644,
    );
    write_mode(
        home,
        ".claude-work/commands/swarm.md",
        "My own swarm notes\n",
        0o644,
    );
}

fn populate_tools_and_shell(home: &Path) {
    for cx in [".codex", ".codex-team"] {
        write_mode(home, &format!("{cx}/rules/orkest.rules"), "rule1", 0o644);
        write_mode(
            home,
            &format!("{cx}/rules/orkest-commands.rules"),
            "rule2",
            0o644,
        );
        write_mode(home, &format!("{cx}/rules/personal.rules"), "keep", 0o644);
    }
    write_mode(home, ".kiro/hooks/orkest-mailbox.json", "{}", 0o644);
    write_mode(
        home,
        ".config/opencode/plugins/orkest-agent-statusline",
        "plug",
        0o644,
    );

    symlink("/opt/repo/bin/ork.mjs", home.join(".local/bin/ork")).unwrap();
    write_mode(home, ".local/bin/ork.mailbox-bak.9001", "old-ork", 0o755);
    write_mode(home, ".local/bin/other.mailbox-bak.9001", "keep-me", 0o755);
    write_mode(
        home,
        ".local/bin/monitor",
        "#!/bin/sh\nexec node /opt/local/share/monitor/cli.mjs \"$@\"\n",
        0o755,
    );
    write_mode(home, ".local/bin/rg-helper", "#!/bin/sh\necho hi\n", 0o755);

    write_mode(
        home,
        ".config/orkest/shell.zsh",
        "# Generated by Orkest setup.\n. ~/.config/orchestrate/orkest.sh\n",
        0o644,
    );
    write_mode(
        home,
        ".config/orchestrate/orkest.sh",
        "# Generated by Orkest setup.\n_helper() {\n  :\n}\nork() {\n  :\n}\nclaude() {\n  _claude_mode_flag\n}\nagy() {\n  --dangerously-skip-permissions\n}\nkiro() {\n  kiro-cli\n}\n",
        0o644,
    );
    symlink("orchestrate", home.join(".config/agent-executor")).unwrap();
    write_mode(
        home,
        ".zshrc",
        "# user top\n# >>> orkest (managed) >>>\nsource ~/.config/orkest/shell.zsh\n# <<< orkest (managed) <<<\n# user bottom\n",
        0o600,
    );
}

fn populate_platform_displays(home: &Path, is_mac: bool) {
    if is_mac {
        for label in [
            "dev.loftshed.agent-mailbox", "local.monitor.observer", "local.monitor.bar",
            "local.ai-usage.bar",
        ] {
            write_mode(
                home,
                &format!("Library/LaunchAgents/{label}.plist"),
                "<plist/>",
                0o644,
            );
        }
        write_mode(
            home,
            "Library/LaunchAgents/com.user.backup.plist",
            "<plist/>",
            0o644,
        );
        write_mode(
            home,
            "Applications/Monitor.app/Contents/Info.plist",
            "<plist><string>local.monitor.bar</string></plist>",
            0o644,
        );
        write_mode(
            home,
            "Applications/AI Usage.app/Contents/Info.plist",
            "<plist><string>com.other.app</string></plist>",
            0o644,
        );
    } else {
        for rel in [
            ".local/share/plasma/plasmoids/com.loftshed.monitor/metadata.json",
            ".local/share/plasma/plasmoids/com.loftshed.aiusage/metadata.json",
            ".local/share/plasma/plasmoids/org.kde.clock/metadata.json",
        ] {
            write_mode(home, rel, "{}", 0o644);
        }
    }
}

fn populate_json_configs(home: &Path) {
    write_mode(
        home,
        ".config/orchestrate/config.json",
        r#"{"auto_update": true, "repo_policies": {"~/proj": []}}"#,
        0o600,
    );
    write_mode(
        home,
        ".config/orchestrate/command-approval.json",
        r#"{"files": {"/abs/settings.json": {"entries": ["Bash(ork:*)"], "ask_entries": ["Bash(ork chief:*)"]}, "/abs/opencode.jsonc": {"entries": ["ork *"], "ask_entries": []}}}"#,
        0o600,
    );
    write_mode(
        home,
        ".cache/orchestrate/mailbox-daemon-v1/state.json",
        r#"{"pid": 31337}"#,
        0o600,
    );
    write_mode(
        home,
        ".claude.json",
        "{\n  \"mcpServers\": {\n    \"monitor\": {\"command\": \"/u/.local/bin/monitor\"},\n    \"ai-usage\": {\"command\": \"/u/.local/bin/ai-usage\"},\n    \"peer-mailbox\": {\"url\": \"http://127.0.0.1:8765/mcp\"},\n    \"github\": {\"command\": \"gh-mcp\"}\n  }\n}\n",
        0o600,
    );
    write_mode(
        home,
        ".claude-work/.claude.json",
        "{\"mcpServers\": {\"monitor\": {\"command\": \"/usr/bin/other-monitor\"}}}\n",
        0o600,
    );
    write_mode(
        home,
        ".claude/settings.json",
        "{\n  \"statusLine\": {\"command\": \"/cache/ork-fast statusline\"},\n  \"hooks\": {\"PreToolUse\": [{\"command\": \"/cache/ork-fast gate-hook --harness claude-code\"}]},\n  \"permissions\": {\n    \"allow\": [\"Bash(ork:*)\", \"Bash(git diff:*)\"],\n    \"ask\": [\"Bash(ork chief:*)\"]\n  }\n}\n",
        0o600,
    );
    write_mode(
        home,
        ".gemini/antigravity-cli/settings.json",
        "{\"statusLine\": {\"command\": \"python3 agent_statusline.py\"}, \"permissions\": {\"allow\": [\"Bash(ork:*)\"]}}\n",
        0o600,
    );
    for mcp_file in [
        ".gemini/config/mcp_config.json",
        ".gemini/settings.json",
        ".kiro/settings/mcp.json",
    ] {
        write_mode(
            home,
            mcp_file,
            "{\"mcpServers\": {\"monitor\": {\"command\": \"/x/bin/monitor\"}, \"peer-mailbox\": {\"url\": \"http://127.0.0.1:9999/mcp\"}, \"keep\": {\"command\": \"ok\"}}}\n",
            0o600,
        );
    }
    write_mode(
        home,
        ".config/opencode/opencode.jsonc",
        "{\n  // user comment\n  \"mcp\": {\n    \"ai-usage\": {\"command\": \"/x/bin/ai-usage\"},\n    \"peer-mailbox\": {\"command\": [\"python3\", \"/opt/mailbox_mcp.py\"]},\n    \"docs\": {\"command\": \"docs-mcp\"},\n  },\n  \"permission\": {\n    \"bash\": {\n      \"ork *\": \"allow\",\n      \"git *\": \"allow\",\n    }\n  }\n}\n",
        0o600,
    );
}

fn populate_toml_and_hook_configs(home: &Path, is_mac: bool) {
    write_mode(
        home,
        ".codex/hooks.json",
        "{\"hooks\": {\"PreToolUse\": [{\"command\": \"python3 /old/gate.py hook --harness codex\"}]}}\n",
        0o600,
    );
    write_mode(
        home,
        ".gemini/config/hooks.json",
        "{\"old\": {\"Stop\": [{\"command\": \"python3 /old/peer_mailbox.py hook --harness gemini --event Stop\"}]}}\n",
        0o600,
    );
    write_mode(
        home,
        ".codex/config.toml",
        "model = \"gpt-5\"\n\n[mcp_servers.\"monitor\"]\ncommand = \"/x/bin/monitor\"\n\n[mcp_servers.orkest-statusline]\ncommand = \"ork-fast\"\n\n[mcp_servers.peer-mailbox]\nurl = \"http://127.0.0.1:8765/mcp\"\n\n[tui]\nstatus_line_provider = \"orkest-statusline\"\n\n[features]\ntui_extensions_statusline = true\nkeep_feat = true\n",
        0o600,
    );
    write_mode(
        home,
        ".config/herdr/config.toml",
        "tab_bar_right = [{ command = \"ork herdr-status\" }]\n\n[[keys.command]]\nkey = \"ctrl+o\"\ncommand = \"orkest.swarms.toggle\"\n\n[[keys.command]]\nkey = \"ctrl+t\"\ncommand = \"tab.new\"\n",
        0o644,
    );
    write_mode(
        home,
        ".config/herdr/plugins.json",
        r#"{"plugins": ["orkest.swarms", "user.plugin"]}"#,
        0o644,
    );
    if !is_mac {
        write_mode(
            home,
            ".config/plasma-org.kde.plasma.desktop-appletsrc",
            "[Containments][1]\nplugin=com.loftshed.monitor\n",
            0o644,
        );
    }
}

fn populate_herdr_desktop(home: &Path) {
    write_mode(
        home,
        ".config/herdr-app/layouts/my-amp.json",
        "{\n  \"id\": \"orkest\",\n  \"theme\": {\"light\": \"winamp-silver\", \"dark\": \"winamp-amber\"},\n  \"toast\": \"amp-toast\",\n  \"panel\": {\"id\": \"orkest\", \"active\": \"orkest\", \"mod\": \"amp-orkest\"},\n  \"side\": {\"mod\": \"orkest-side\"}\n}\n",
        0o644,
    );
    write_mode(
        home,
        ".config/herdr-app/layouts/plain-user.json",
        "{\"id\": \"plain\", \"theme\": \"winamp-subtle\", \"content\": {\"mod\": \"files\"}}\n",
        0o644,
    );
    write_mode(
        home,
        ".config/herdr-app/layouts/.state/my-amp.json",
        "{\"id\": \"orkest\", \"panel\": {\"mod\": \"amp-orkest\", \"width\": 320}}\n",
        0o644,
    );
    write_mode(
        home,
        ".config/herdr-app/layouts/.state/plain-user.json",
        "{\"id\": \"plain\", \"content\": {\"mod\": \"files\"}}\n",
        0o644,
    );
    write_mode(
        home,
        ".config/herdr-app/layouts/.orkest-managed.json",
        "{}",
        0o644,
    );
    write_mode(
        home,
        ".config/herdr-app/keys.json",
        "{\"ctrl+1\": \"mod.open:orkest\", \"ctrl+2\": \"orkest-tabs.toggle\", \"ctrl+3\": \"amp-deck.minimise\", \"ctrl+4\": \"files.open\"}\n",
        0o644,
    );
    write_mode(
        home,
        ".config/herdr-app/programs.json",
        "{\"programs\": {\"ork-claude\": {\"run\": \"ork claude\"}, \"ork-codex\": {\"run\": \"claude-custom\"}, \"shell\": {\"run\": \"zsh\"}}}\n",
        0o644,
    );
    write_mode(
        home,
        ".config/herdr-app/mods/orkest/.orkest-managed.json",
        "{}",
        0o644,
    );
    write_mode(
        home,
        ".config/herdr-app/mods/amp-pane/shared/client.js",
        "// ork-fast\n",
        0o644,
    );
    write_mode(
        home,
        ".config/herdr-app/mods/amp-toast/index.js",
        "// mine\n",
        0o644,
    );
    write_mode(
        home,
        ".config/herdr-app/mods/.orkest-managed.json",
        "{}",
        0o644,
    );
    write_mode(
        home,
        ".config/herdr-app/themes/winamp-silver.json",
        "{\"bg\": \"#ccc\"}",
        0o644,
    );
}

fn populate_leftovers(home: &Path, is_mac: bool) {
    write_mode(
        home,
        ".claude/CLAUDE.md",
        "Check work progress, or run `ork chief` and `run_agent.py`.\n",
        0o644,
    );
    symlink("../.claude/CLAUDE.md", home.join(".claude-work/CLAUDE.md")).unwrap();
    if !is_mac {
        write_mode(
            home,
            ".config/systemd/user/mailbox.service",
            "ExecStart=/usr/bin/python3 /opt/mailbox_daemon.py\n",
            0o644,
        );
    }
    fs::create_dir_all(home.join(".local/share/monitor")).unwrap();
}

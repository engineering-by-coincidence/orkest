//! Editing shared JSON, JSONC, TOML and shell configuration files of the previous tool, and
//! backing up files that `ork setup` or `herdr` will rewrite.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::copies::Tracker;
use super::json::PathState;
use super::move_away::{claude_homes, codex_homes};
use super::{json, shell, toml};
use crate::install::Log;

const SETUP_MARKERS: [&str; 4] = ["ork-fast", "peer-mailbox", "peer_mailbox.py", "gate.py"];

#[derive(Default)]
struct Approvals {
    entries: BTreeSet<String>,
    ask_entries: BTreeSet<String>,
}

impl Approvals {
    fn all_bash_keys(&self) -> BTreeSet<&str> {
        self.entries
            .iter()
            .chain(self.ask_entries.iter())
            .map(String::as_str)
            .collect()
    }
}

/// Every file that `ork setup` may rewrite on this home.
pub(super) fn setup_target_files(home: &Path) -> Vec<PathBuf> {
    let usual_claude = home.join(".claude");
    let mut files = Vec::new();
    for ch in claude_homes(home) {
        files.push(ch.join("settings.json"));
        if ch == usual_claude {
            files.push(home.join(".claude.json"));
        } else {
            files.push(ch.join(".claude.json"));
        }
    }
    for cx in codex_homes(home) {
        files.push(cx.join("hooks.json"));
        files.push(cx.join("config.toml"));
    }
    files.push(home.join(".gemini/config/hooks.json"));
    files.push(home.join(".gemini/config/mcp_config.json"));
    files
}

/// Copies any `ork setup` target file that still names the previous tool's hooks or `peer-mailbox`
/// server before `ork setup` overwrites it. Returns `true` only when every needed copy succeeded.
pub(super) fn backup_files_before_setup(tracker: &mut Tracker<'_>, log: &mut Log) -> bool {
    let mut all_copied = true;
    for abs in setup_target_files(&tracker.machine.home) {
        let Some(text) = tracker.read_effective(&abs) else {
            continue;
        };
        if !SETUP_MARKERS.iter().any(|marker| text.contains(marker)) {
            continue;
        }
        let Some(rel) = tracker.rel_of(&abs) else {
            continue;
        };
        if let Err(problem) = tracker.backup_before_external(&rel) {
            log.problem(&problem);
            all_copied = false;
        }
    }
    tracker.flags.setup_skipped = !all_copied;
    all_copied
}

pub(super) fn edit_all_configs(tracker: &mut Tracker<'_>, log: &mut Log) {
    let approvals = load_approvals(tracker, log);
    edit_claude_jsons(tracker, log);
    edit_claude_and_antigravity_settings(tracker, log, &approvals);
    edit_other_mcp_configs(tracker, log);
    edit_opencode_configs(tracker, log, &approvals);
    edit_toml_configs(tracker, log);
    unlink_herdr_cli_plugin(tracker, log);
}

/// Replaces the managed block in `~/.zshrc`, returning `true` when it succeeded or no managed
/// block was present.
pub(super) fn edit_zshrc(tracker: &mut Tracker<'_>, log: &mut Log, alias_lines: &[String]) -> bool {
    tracker.edit_file(log, Path::new(".zshrc"), |text| {
        if text.trim().is_empty() {
            return Ok(None);
        }
        shell::replace_zshrc_block(text, alias_lines)
            .map(|opt| opt.map(|after| (after, vec!["managed block".to_owned()])))
            .map_err(str::to_owned)
    })
}

fn load_approvals(tracker: &Tracker<'_>, log: &mut Log) -> Approvals {
    let mut approvals = Approvals::default();
    let mut seen = BTreeSet::new();
    for rel in [
        ".config/orchestrate/command-approval.json",
        ".config/agent-executor/command-approval.json",
    ] {
        let path = tracker.machine.home.join(rel);
        if fs::symlink_metadata(&path).is_err() {
            continue;
        }
        let canon = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !seen.insert(canon) {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            log.problem(&format!("~/{rel}: could not read file"));
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        if !json::is_valid_object(&text) {
            log.problem(&format!("~/{rel}: invalid JSON"));
            continue;
        }
        absorb_approval_records(&text, &mut approvals);
    }
    approvals
}

fn absorb_approval_records(text: &str, approvals: &mut Approvals) {
    let Some(files) = json::object_members_at(text, &["files"]) else {
        return;
    };
    for (_, record_raw) in files {
        if let Some(items) = json::string_array_at(record_raw, &["entries"]) {
            approvals.entries.extend(items);
        }
        if let Some(items) = json::string_array_at(record_raw, &["ask_entries"]) {
            approvals.ask_entries.extend(items);
        }
    }
}

fn edit_claude_jsons(tracker: &mut Tracker<'_>, log: &mut Log) {
    let mut targets = vec![Path::new(".claude.json").to_path_buf()];
    for ch in claude_homes(&tracker.machine.home) {
        if let Some(rel) = tracker.rel_of(&ch.join(".claude.json")) {
            targets.push(rel);
        }
    }
    for rel in targets {
        tracker.edit_file(log, &rel, |text| {
            if text.trim().is_empty() {
                return Ok(None);
            }
            if !json::is_valid_object(text) {
                return Err("invalid JSON".to_owned());
            }
            Ok(cut_optional_members(
                text,
                &["mcpServers"],
                "mcpServers",
                is_monitor_or_ai_usage,
            ))
        });
    }
}

fn edit_claude_and_antigravity_settings(
    tracker: &mut Tracker<'_>,
    log: &mut Log,
    approvals: &Approvals,
) {
    let mut settings_files = Vec::new();
    for ch in claude_homes(&tracker.machine.home) {
        if let Some(rel) = tracker.rel_of(&ch.join("settings.json")) {
            settings_files.push((rel, true));
        }
    }
    settings_files.push((
        Path::new(".gemini/antigravity-cli/settings.json").to_path_buf(),
        true,
    ));
    for extra in [
        ".gemini/antigravity/settings.json",
        ".gemini/antigravity-ide/settings.json",
    ] {
        settings_files.push((Path::new(extra).to_path_buf(), false));
    }

    for (rel, check_status_line) in settings_files {
        tracker.edit_file(log, &rel, |text| {
            edit_settings_json(text, check_status_line, approvals)
        });
    }
}

fn edit_settings_json(
    text: &str,
    check_status_line: bool,
    approvals: &Approvals,
) -> Result<Option<(String, Vec<String>)>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    if !json::is_valid_object(text) {
        return Err("invalid JSON".to_owned());
    }
    let mut current = text.to_owned();
    let mut labels = Vec::new();

    if check_status_line
        && let Some((next, names)) =
            cut_optional_members(&current, &[], "", is_previous_status_line)
    {
        current = next;
        labels.extend(names);
    }
    if !approvals.entries.is_empty()
        && let Some((next, _)) =
            cut_optional_elements(&current, &["permissions", "allow"], &approvals.entries)
    {
        current = next;
        labels.push("permissions.allow".to_owned());
    }
    if !approvals.ask_entries.is_empty()
        && let Some((next, _)) =
            cut_optional_elements(&current, &["permissions", "ask"], &approvals.ask_entries)
    {
        current = next;
        labels.push("permissions.ask".to_owned());
    }
    Ok((!labels.is_empty()).then_some((current, labels)))
}

fn edit_other_mcp_configs(tracker: &mut Tracker<'_>, log: &mut Log) {
    for rel in [
        ".gemini/config/mcp_config.json",
        ".gemini/settings.json",
        ".kiro/settings/mcp.json",
    ] {
        tracker.edit_file(log, Path::new(rel), |text| {
            if text.trim().is_empty() {
                return Ok(None);
            }
            if !json::is_valid_object(text) {
                return Err("invalid JSON".to_owned());
            }
            Ok(cut_optional_members(
                text,
                &["mcpServers"],
                "mcpServers",
                is_previous_mcp_server,
            ))
        });
    }
}

fn edit_opencode_configs(tracker: &mut Tracker<'_>, log: &mut Log, approvals: &Approvals) {
    let bash_keys = approvals.all_bash_keys();
    for rel in [
        ".config/opencode/opencode.jsonc",
        ".config/opencode/opencode.json",
    ] {
        tracker.edit_file(log, Path::new(rel), |text| {
            if text.trim().is_empty() {
                return Ok(None);
            }
            if !json::is_valid_object(text) {
                return Err("invalid JSON".to_owned());
            }
            let mut current = text.to_owned();
            let mut labels = Vec::new();
            if let Some((next, names)) =
                cut_optional_members(&current, &["mcp"], "mcp", is_previous_mcp_server)
            {
                current = next;
                labels.extend(names);
            }
            if !bash_keys.is_empty()
                && let Some((next, _)) = cut_optional_members(
                    &current,
                    &["permission", "bash"],
                    "permission.bash",
                    |key, _| bash_keys.contains(key),
                )
            {
                current = next;
                labels.push("permission.bash".to_owned());
            }
            Ok((!labels.is_empty()).then_some((current, labels)))
        });
    }
}

fn edit_toml_configs(tracker: &mut Tracker<'_>, log: &mut Log) {
    for codex_home in codex_homes(&tracker.machine.home) {
        if let Some(rel) = tracker.rel_of(&codex_home.join("config.toml")) {
            tracker.edit_file(log, &rel, |text| {
                toml::edit_codex_config(text).map_err(str::to_owned)
            });
        }
    }
    tracker.edit_file(log, Path::new(".config/herdr/config.toml"), |text| {
        toml::edit_herdr_config(text).map_err(str::to_owned)
    });
}

fn unlink_herdr_cli_plugin(tracker: &mut Tracker<'_>, log: &mut Log) {
    let rel = Path::new(".config/herdr/plugins.json");
    let plugins = tracker.machine.home.join(rel);
    let mentions_swarms = fs::read_to_string(plugins).is_ok_and(|t| t.contains("orkest.swarms"));
    if !mentions_swarms {
        return;
    }
    if let Err(problem) = tracker.backup_before_external(rel) {
        log.problem(&problem);
        return;
    }
    if !tracker.machine.is_check
        && tracker
            .machine
            .call("herdr", &["plugin", "unlink", "orkest.swarms"])
            .is_none()
    {
        tracker.flags.herdr_unlink_failed = true;
        return;
    }
    tracker.record(log, "unlink", "orkest.swarms");
}

fn cut_optional_members(
    text: &str,
    path: &[&str],
    prefix: &str,
    should_cut: impl FnMut(&str, &str) -> bool,
) -> Option<(String, Vec<String>)> {
    if json::check_container(text, path, true) != PathState::Found {
        return None;
    }
    let (after, names) = json::cut_at(text, path, should_cut)?;
    if names.is_empty() {
        return None;
    }
    let labels = names
        .into_iter()
        .map(|name| {
            if prefix.is_empty() {
                name
            } else {
                format!("{prefix}.{name}")
            }
        })
        .collect();
    Some((after, labels))
}

fn cut_optional_elements(
    text: &str,
    path: &[&str],
    targets: &BTreeSet<String>,
) -> Option<(String, Vec<String>)> {
    if json::check_container(text, path, false) != PathState::Found {
        return None;
    }
    let (after, names) = json::cut_at(text, path, |_, raw| {
        json::decode_string(raw).is_some_and(|val| targets.contains(&val))
    })?;
    (!names.is_empty()).then_some((after, names))
}

fn is_monitor_or_ai_usage(key: &str, raw_val: &str) -> bool {
    (key == "monitor" && raw_val.contains("/bin/monitor\""))
        || (key == "ai-usage" && raw_val.contains("/bin/ai-usage\""))
}

fn is_previous_mcp_server(key: &str, raw_val: &str) -> bool {
    is_monitor_or_ai_usage(key, raw_val)
        || (key == "peer-mailbox"
            && (raw_val.contains("127.0.0.1") || raw_val.contains("mailbox_mcp.py")))
}

fn is_previous_status_line(key: &str, raw_val: &str) -> bool {
    key == "statusLine"
        && (raw_val.contains("ork-fast statusline") || raw_val.contains("agent_statusline.py"))
}

//! Assembling the "Left for you:" reminders after `ork setup` has run.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::configs::setup_target_files;
use super::copies::Tracker;
use super::move_away::{claude_homes, codex_homes};
use crate::install::Machine;

const FIXED_WORDS: [&str; 6] = [
    "run_agent.py", "peer-mailbox", "ork-fast", "orkest.sh", "mailbox_daemon.py", "observe.mjs",
];

const SETUP_CLEANED_WORDS: [&str; 2] = ["ork-fast", "peer-mailbox"];

const ORK_SUBCOMMANDS: [&str; 9] = [
    "label", "chief", "hall", "rooms", "horde", "side", "policy", "progress", "update",
];

const DATA_DIRS: [&str; 11] = [
    ".cache/orchestrate",
    ".config/orchestrate",
    ".config/orkest",
    ".config/monitor",
    ".cache/monitor",
    ".local/share/orchestrate",
    ".local/share/monitor",
    ".local/share/monitor-backups",
    ".local/share/monitor-observer",
    ".local/share/monitor-observations",
    ".local/state/orkest",
];

const SHELL_STARTUPS: [&str; 6] = [
    ".zshrc", ".zprofile", ".zshenv", ".bashrc", ".bash_profile", ".profile",
];

pub(super) fn collect_notes(tracker: &Tracker<'_>, ork_existed_before: bool) -> Vec<String> {
    let home = &tracker.machine.home;
    let is_switch_or_fresh = tracker.switched || !ork_existed_before;
    let mut notes = Vec::new();

    if tracker.switched {
        notes.push(
            "Restart the sessions that are open: until then they work with what they have loaded."
                .to_owned(),
        );
    }
    if tracker.flags.zshrc_replaced {
        notes.push(
            "Open new terminals: a shell that is open still has the previous start functions, which fail now."
                .to_owned(),
        );
    }
    let has_codex = !codex_homes(home).is_empty()
        || tracker
            .machine
            .codex_home
            .as_ref()
            .is_some_and(|cx| cx.is_dir());
    if is_switch_or_fresh && has_codex {
        notes.push("In Codex, trust the hooks under /hooks.".to_owned());
    }
    if is_switch_or_fresh {
        notes.push(
            "Give agents the permissions that README.md lists under \"Install\", if you want them to use ork without asking."
                .to_owned(),
        );
    }
    if had_repo_policies(home) && !home.join(".config/ork/policy.json").exists() {
        notes.push(
            "The previous tool had rules about what may be used where. They are not taken over: write yours into ~/.config/ork/policy.json, as README.md shows."
                .to_owned(),
        );
    }
    if !tracker.machine.is_mac && has_old_plasma_applet(home) {
        notes.push("Add the widget Ork Quota to the panel and remove the old one.".to_owned());
    }
    if tracker.flags.herdr_unlink_failed {
        notes.push("Run herdr plugin unlink orkest.swarms.".to_owned());
    }
    let named = files_naming_previous_commands(tracker);
    if !named.is_empty() {
        notes.push(format!(
            "These files still name commands of the previous tool: {}",
            named.join(", ")
        ));
    }
    let data = leftover_data_dirs(home);
    if !data.is_empty() {
        notes.push(format!(
            "Its data is still there and nothing reads it now: {}. Delete it when no old session is open.",
            data.join(", ")
        ));
    }
    notes
}

fn had_repo_policies(home: &Path) -> bool {
    for rel in [
        ".config/orchestrate/config.json",
        ".config/agent-executor/config.json",
    ] {
        if let Ok(text) = fs::read_to_string(home.join(rel))
            && (text.contains("repo_policies") || text.contains("repoPolicies"))
        {
            return true;
        }
    }
    false
}

fn has_old_plasma_applet(home: &Path) -> bool {
    fs::read_to_string(home.join(".config/plasma-org.kde.plasma.desktop-appletsrc"))
        .is_ok_and(|text| text.contains("plugin=com.loftshed."))
}

fn leftover_data_dirs(home: &Path) -> Vec<String> {
    DATA_DIRS
        .iter()
        .filter(|rel| fs::symlink_metadata(home.join(rel)).is_ok())
        .map(|rel| format!("~/{rel}"))
        .collect()
}

fn files_naming_previous_commands(tracker: &Tracker<'_>) -> Vec<String> {
    let setup_canons: BTreeSet<PathBuf> = if tracker.machine.is_check {
        setup_target_files(tracker.machine)
            .into_iter()
            .filter_map(|p| fs::canonicalize(p).ok())
            .collect()
    } else {
        BTreeSet::new()
    };
    let candidates = candidate_files(tracker.machine);
    let mut seen_canon = BTreeSet::new();
    let mut findings = Vec::new();
    for path in candidates {
        let Ok(canon) = fs::canonicalize(&path) else {
            continue;
        };
        if !canon.is_file() || !seen_canon.insert(canon.clone()) {
            continue;
        }
        let Some(text) = tracker.read_effective(&path) else {
            continue;
        };
        let skip_setup_words = setup_canons.contains(&canon);
        let words: Vec<String> = found_command_words(&text)
            .into_iter()
            .filter(|w| !skip_setup_words || !SETUP_CLEANED_WORDS.contains(&w.as_str()))
            .collect();
        if words.is_empty() {
            continue;
        }
        let display = tracker.rel_of(&path).map_or_else(
            || path.display().to_string(),
            |r| format!("~/{}", r.display()),
        );
        findings.push(format!("{display} ({})", words.join(", ")));
    }
    findings
}

fn candidate_files(machine: &Machine<'_>) -> Vec<PathBuf> {
    let home = &machine.home;
    let mut list: Vec<PathBuf> = SHELL_STARTUPS.iter().map(|r| home.join(r)).collect();
    let mut claude = claude_homes(home);
    if let Some(ch) = &machine.claude_home
        && ch.is_dir()
        && !claude.contains(ch)
    {
        claude.push(ch.clone());
    }
    let mut codex = codex_homes(home);
    if let Some(cx) = &machine.codex_home
        && cx.is_dir()
        && !codex.contains(cx)
    {
        codex.push(cx.clone());
    }
    for ch in &claude {
        list.push(ch.join("CLAUDE.md"));
    }
    for cx in &codex {
        list.push(cx.join("AGENTS.md"));
    }
    for rel in [
        ".gemini/GEMINI.md", ".gemini/config/AGENTS.md", ".config/opencode/AGENTS.md",
    ] {
        list.push(home.join(rel));
    }
    for ch in &claude {
        list.push(ch.join("settings.json"));
    }
    for rel in [
        ".gemini/config/mcp_config.json",
        ".gemini/settings.json",
        ".kiro/settings/mcp.json",
        ".config/opencode/opencode.jsonc",
        ".config/opencode/opencode.json",
        ".gemini/antigravity-cli/settings.json",
    ] {
        list.push(home.join(rel));
    }
    for cx in &codex {
        list.push(cx.join("config.toml"));
    }
    list.push(home.join(".config/herdr/config.toml"));
    for cx in &codex {
        list.push(cx.join("hooks.json"));
    }
    list.push(home.join(".gemini/config/hooks.json"));
    let mut systemd: Vec<PathBuf> = fs::read_dir(home.join(".config/systemd/user"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    systemd.sort();
    list.extend(systemd);
    list
}

pub(super) fn found_command_words(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for word in FIXED_WORDS {
        if text.contains(word) {
            found.push(word.to_owned());
        }
    }
    for sub in ORK_SUBCOMMANDS {
        if contains_ork_subcommand(text, sub) {
            found.push(format!("ork {sub}"));
        }
    }
    found
}

fn contains_ork_subcommand(text: &str, sub: &str) -> bool {
    let needle = format!("ork {sub}");
    let bytes = text.as_bytes();
    let mut offset = 0;
    while let Some(rel_idx) = text.get(offset..).and_then(|s| s.find(&needle)) {
        let idx = offset + rel_idx;
        let end = idx + needle.len();
        let prev_ok = idx == 0
            || !bytes
                .get(idx - 1)
                .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
        let next_ok = !bytes
            .get(end)
            .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
        if prev_ok && next_ok {
            return true;
        }
        offset = idx + 3;
    }
    false
}

//! Discovering and moving away files, links, directories and services of the previous tool.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Instant;

use super::copies::{MovedOrk, Tracker, normalize_lexical};
use super::{json, shell};
use crate::install::Log;

const LINK_SKILLS: [&str; 4] = ["orchestrate", "agent-executor", "monitor", "ai-usage"];
const DIR_SKILLS: [&str; 5] = ["swarm", "cleanup", "side", "update", "chief"];
const ALL_SKILLS: [&str; 9] = [
    "orchestrate", "agent-executor", "monitor", "ai-usage", "swarm", "cleanup", "side", "update",
    "chief",
];
const SKILL_LINK_PATTERNS: [&str; 5] = [
    "/orkest/", "/agent-executor", "/claude-whisperer/", "/share/monitor/", "/share/ai-usage/",
];
const SLASH_COMMANDS: [&str; 7] = [
    "account", "chief", "cleanup", "horde", "side", "swarm", "update",
];
const MAIL_LAUNCH_AGENT: &str = "dev.loftshed.agent-mailbox";
const EARLY_LAUNCH_AGENTS: [&str; 3] = [
    "local.monitor.observer", "local.monitor.bar", "local.ai-usage.bar",
];
const BAR_AGENTS: [&str; 2] = ["local.monitor.bar", "local.ai-usage.bar"];
const MACOS_APPS: [&str; 2] = ["Applications/Monitor.app", "Applications/AI Usage.app"];
const PLASMA_WIDGETS: [&str; 2] = [
    ".local/share/plasma/plasmoids/com.loftshed.monitor",
    ".local/share/plasma/plasmoids/com.loftshed.aiusage",
];
const SHELL_FILES: [&str; 3] = [
    ".config/orkest/shell.zsh",
    ".config/orchestrate/orkest.sh",
    ".config/agent-executor/orkest.sh",
];

pub(super) fn mentions(text: &str) -> bool {
    text.to_ascii_lowercase().contains("orkest")
        || text.contains("run_agent.py")
        || text.contains("ork-fast")
}

pub(super) fn is_ork_command(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        return fs::read_link(path)
            .is_ok_and(|target| target.to_string_lossy().ends_with("/ork.mjs"));
    }
    meta.file_type().is_file()
        && fs::read_to_string(path).is_ok_and(|text| text.contains("/ork.mjs"))
}

pub(super) fn claude_homes(home: &Path) -> Vec<PathBuf> {
    prefixed_homes(home, ".claude", ".claude-")
}

pub(super) fn codex_homes(home: &Path) -> Vec<PathBuf> {
    prefixed_homes(home, ".codex", ".codex-")
}

pub(super) fn skill_homes(home: &Path) -> Vec<PathBuf> {
    let mut homes = claude_homes(home);
    homes.extend(codex_homes(home));
    for rel in [
        ".gemini/config", ".gemini/antigravity", ".gemini/antigravity-ide", ".config/opencode",
        ".kiro",
    ] {
        let dir = home.join(rel);
        if dir.is_dir() {
            homes.push(dir);
        }
    }
    homes
}

fn prefixed_homes(home: &Path, exact: &str, prefix: &str) -> Vec<PathBuf> {
    let mut homes = Vec::new();
    let main = home.join(exact);
    if main.is_dir() {
        homes.push(main);
    }
    let mut extras: Vec<PathBuf> = fs::read_dir(home)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(prefix))
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    extras.sort();
    homes.extend(extras);
    homes
}

pub(super) fn prepare_previous_ork_replacement(
    tracker: &mut Tracker<'_>,
) -> Result<Option<MovedOrk>, String> {
    tracker.stage_move_ork(Path::new(".local/bin/ork"))
}

pub(super) fn finish_previous_ork_replacement(
    tracker: &mut Tracker<'_>,
    log: &mut Log,
    moved: Option<&MovedOrk>,
) {
    if !tracker.machine.is_check {
        tracker.copied_any = true;
    }
    tracker.record(log, "move", "~/.local/bin/ork");

    let cfg_rel = Path::new(".config/orchestrate/config.json");
    let cfg_abs = tracker.machine.home.join(cfg_rel);
    let has_auto = fs::read_to_string(&cfg_abs)
        .is_ok_and(|t| t.contains("auto_update") || t.contains("autoUpdate"));
    if !has_auto {
        return;
    }
    if let Err(problem) = tracker.backup_before_external(cfg_rel) {
        log.problem(&problem);
        return;
    }
    if tracker.machine.is_check {
        tracker.record(log, "stop", "auto-update");
        return;
    }
    if let Some(moved) = moved {
        let prog = moved.invoke.to_string_lossy();
        if tracker
            .machine
            .call(&prog, &["update", "disable", "--quiet"])
            .is_some()
        {
            tracker.record(log, "stop", "auto-update");
        } else {
            log.problem("~/.local/bin/ork update disable --quiet failed");
        }
    }
}

pub(super) fn capture_shell_aliases(home: &Path) -> Vec<String> {
    let texts: Vec<String> = SHELL_FILES
        .iter()
        .filter_map(|rel| fs::read_to_string(home.join(rel)).ok())
        .collect();
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    shell::aliases_from_generated(&refs)
}

pub(super) fn stop_and_move_login_items(tracker: &mut Tracker<'_>, log: &mut Log) {
    stop_and_move_launch_agents(tracker, log, &EARLY_LAUNCH_AGENTS);
}

fn stop_and_move_launch_agents(tracker: &mut Tracker<'_>, log: &mut Log, labels: &[&str]) {
    if !tracker.machine.is_mac {
        return;
    }
    let present: Vec<&str> = labels
        .iter()
        .copied()
        .filter(|label| {
            let rel = format!("Library/LaunchAgents/{label}.plist");
            fs::symlink_metadata(tracker.machine.home.join(rel)).is_ok()
        })
        .collect();
    if present.is_empty() {
        return;
    }
    if !tracker.machine.is_check && resolve_uid(tracker).is_none() {
        log.problem("id -u failed; could not unload launch agents");
        return;
    }
    for label in present {
        if let Some(uid) = tracker.uid.as_deref() {
            let target = format!("gui/{uid}/{label}");
            let _ = tracker.machine.call("launchctl", &["bootout", &target]);
            if tracker
                .machine
                .call("launchctl", &["print", &target])
                .is_some()
            {
                log.problem(&format!(
                    "{label} is still running; left ~/Library/LaunchAgents/{label}.plist where it is"
                ));
                continue;
            }
        }
        tracker.record(log, "stop", label);
        let rel = PathBuf::from(format!("Library/LaunchAgents/{label}.plist"));
        if tracker.move_away(log, &rel) && BAR_AGENTS.contains(&label) {
            tracker.flags.had_quota_display = true;
        }
    }
}

fn resolve_uid<'a>(tracker: &'a mut Tracker<'_>) -> Option<&'a str> {
    if tracker.uid.is_none() {
        tracker.uid = tracker
            .machine
            .call("id", &["-u"])
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
    }
    tracker.uid.as_deref()
}

pub(super) fn move_non_shell_files(tracker: &mut Tracker<'_>, log: &mut Log) {
    let removed_originals = move_skills_originals(tracker, log);
    move_skills_links(tracker, log, &removed_originals);
    move_slash_commands(tracker, log);
    move_codex_kiro_opencode(tracker, log);
    move_remaining_commands(tracker, log);
    move_desktop_displays(tracker, log);
}

pub(super) fn move_shell_files(tracker: &mut Tracker<'_>, log: &mut Log) {
    let mut seen_canonical = BTreeSet::new();
    for rel_str in SHELL_FILES {
        let rel = Path::new(rel_str);
        let abs = tracker.machine.home.join(rel);
        let Ok(canon) = fs::canonicalize(&abs) else {
            continue;
        };
        if !seen_canonical.insert(canon) {
            continue;
        }
        if fs::read_to_string(&abs).is_ok_and(|t| shell::is_generated_shell(&t)) {
            tracker.move_away(log, rel);
        }
    }
}

fn move_skills_originals(tracker: &mut Tracker<'_>, log: &mut Log) -> BTreeSet<&'static str> {
    let mut removed = BTreeSet::new();
    for name in LINK_SKILLS {
        let rel = PathBuf::from(format!(".agents/skills/{name}"));
        if is_previous_skill_link(&tracker.machine.home.join(&rel)) && tracker.move_away(log, &rel)
        {
            removed.insert(name);
        }
    }
    for name in DIR_SKILLS {
        let rel = PathBuf::from(format!(".agents/skills/{name}"));
        let abs = tracker.machine.home.join(&rel);
        let is_prev_dir = fs::symlink_metadata(&abs).is_ok_and(|m| m.file_type().is_dir())
            && fs::read_to_string(abs.join("SKILL.md")).is_ok_and(|t| mentions(&t));
        if is_prev_dir && tracker.move_away(log, &rel) {
            removed.insert(name);
        }
    }
    move_mailbox_backups(
        tracker,
        log,
        &tracker.machine.home.join(".agents/skills"),
        &ALL_SKILLS,
        false,
    );
    removed
}

fn move_skills_links(
    tracker: &mut Tracker<'_>,
    log: &mut Log,
    removed_originals: &BTreeSet<&'static str>,
) {
    for skill_home in skill_homes(&tracker.machine.home) {
        let skills_dir = skill_home.join("skills");
        for name in ALL_SKILLS {
            let link = skills_dir.join(name);
            if should_move_skill_link(tracker, &skills_dir, &link, name, removed_originals)
                && let Some(rel) = tracker.rel_of(&link)
            {
                tracker.move_away(log, &rel);
            }
        }
        move_mailbox_backups(tracker, log, &skills_dir, &ALL_SKILLS, false);
    }
}

fn should_move_skill_link(
    tracker: &Tracker<'_>,
    skills_dir: &Path,
    link: &Path,
    name: &str,
    removed_originals: &BTreeSet<&'static str>,
) -> bool {
    if !fs::symlink_metadata(link).is_ok_and(|m| m.file_type().is_symlink()) {
        return false;
    }
    let Ok(raw_target) = fs::read_link(link) else {
        return false;
    };
    let target_str = raw_target.to_string_lossy();
    if SKILL_LINK_PATTERNS.iter().any(|p| target_str.contains(p)) {
        return true;
    }
    let resolved = normalize_lexical(&skills_dir.join(&raw_target));
    let expected_home = normalize_lexical(&tracker.machine.home.join(".agents/skills").join(name));
    let expected_canon = normalize_lexical(&tracker.canon_home.join(".agents/skills").join(name));
    if resolved != expected_home && resolved != expected_canon {
        return false;
    }
    removed_originals.contains(name)
        || fs::symlink_metadata(tracker.machine.home.join(".agents/skills").join(name)).is_err()
}

fn is_previous_skill_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
        && fs::read_link(path).is_ok_and(|target| {
            let text = target.to_string_lossy();
            SKILL_LINK_PATTERNS.iter().any(|p| text.contains(p))
        })
}

fn move_slash_commands(tracker: &mut Tracker<'_>, log: &mut Log) {
    for claude_home in claude_homes(&tracker.machine.home) {
        let cmds_dir = claude_home.join("commands");
        for name in SLASH_COMMANDS {
            let file = cmds_dir.join(format!("{name}.md"));
            if fs::symlink_metadata(&file).is_ok()
                && fs::read_to_string(&file).is_ok_and(|t| mentions(&t))
                && let Some(rel) = tracker.rel_of(&file)
            {
                tracker.move_away(log, &rel);
            }
        }
        move_mailbox_backups(tracker, log, &cmds_dir, &SLASH_COMMANDS, true);
    }
}

fn move_mailbox_backups(
    tracker: &mut Tracker<'_>,
    log: &mut Log,
    dir: &Path,
    allowed_names: &[&str],
    allow_md_suffix: bool,
) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for path in entries {
        let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if is_matching_backup_name(fname, allowed_names, allow_md_suffix)
            && let Some(rel) = tracker.rel_of(&path)
        {
            tracker.move_away(log, &rel);
        }
    }
}

fn is_matching_backup_name(fname: &str, allowed_names: &[&str], allow_md_suffix: bool) -> bool {
    let Some((prefix, digits)) = fname.split_once(".mailbox-bak.") else {
        return false;
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let base = if allow_md_suffix {
        prefix.strip_suffix(".md").unwrap_or(prefix)
    } else {
        prefix
    };
    allowed_names.contains(&base)
}

fn move_codex_kiro_opencode(tracker: &mut Tracker<'_>, log: &mut Log) {
    for codex_home in codex_homes(&tracker.machine.home) {
        for rule in ["rules/orkest.rules", "rules/orkest-commands.rules"] {
            if let Some(rel) = tracker.rel_of(&codex_home.join(rule)) {
                tracker.move_away(log, &rel);
            }
        }
    }
    tracker.move_away(log, Path::new(".kiro/hooks/orkest-mailbox.json"));
    tracker.move_away(
        log,
        Path::new(".config/opencode/plugins/orkest-agent-statusline"),
    );
}

fn move_remaining_commands(tracker: &mut Tracker<'_>, log: &mut Log) {
    move_mailbox_backups(
        tracker,
        log,
        &tracker.machine.home.join(".local/bin"),
        &["ork"],
        false,
    );
    let mon_rel = Path::new(".local/bin/monitor");
    let mon_abs = tracker.machine.home.join(mon_rel);
    let is_prev_mon = fs::symlink_metadata(&mon_abs).is_ok_and(|m| m.file_type().is_file())
        && fs::read_to_string(&mon_abs).is_ok_and(|t| t.contains("/share/monitor/"));
    if is_prev_mon {
        tracker.move_away(log, mon_rel);
    }
}

fn move_desktop_displays(tracker: &mut Tracker<'_>, log: &mut Log) {
    if tracker.machine.is_mac {
        for app_rel in MACOS_APPS {
            let info = tracker
                .machine
                .home
                .join(app_rel)
                .join("Contents/Info.plist");
            let matches = fs::read_to_string(info)
                .is_ok_and(|t| t.contains("local.monitor.bar") || t.contains("local.ai-usage.bar"));
            if matches && tracker.move_away(log, Path::new(app_rel)) {
                tracker.flags.had_quota_display = true;
            }
        }
    } else {
        for widget_rel in PLASMA_WIDGETS {
            if tracker.move_away(log, Path::new(widget_rel)) {
                tracker.flags.had_quota_display = true;
            }
        }
    }
}

pub(super) fn stop_mail_service(tracker: &mut Tracker<'_>, log: &mut Log) {
    stop_and_move_launch_agents(tracker, log, &[MAIL_LAUNCH_AGENT]);

    let state_path = tracker
        .machine
        .home
        .join(".cache/orchestrate/mailbox-daemon-v1/state.json");
    let Ok(text) = fs::read_to_string(state_path) else {
        return;
    };
    let Some(pid) = json::u32_at(&text, &["pid"]).filter(|&p| p > 0) else {
        return;
    };
    let pid_str = pid.to_string();
    if !is_mail_daemon_alive(tracker, &pid_str) {
        return;
    }
    if tracker.machine.is_check {
        tracker.record(log, "stop", "mailbox_daemon.py");
        return;
    }
    let killed = tracker.machine.call("kill", &[&pid_str]).is_some();
    if !killed && is_mail_daemon_alive(tracker, &pid_str) {
        log.problem(&format!("kill {pid_str} failed for mailbox_daemon.py"));
        return;
    }
    if !wait_for_daemon_exit(tracker, &pid_str) {
        log.problem(&format!(
            "mailbox_daemon.py (pid {pid_str}) is still running after kill"
        ));
        return;
    }
    tracker.record(log, "stop", "mailbox_daemon.py");
}

fn is_mail_daemon_alive(tracker: &Tracker<'_>, pid_str: &str) -> bool {
    tracker
        .machine
        .call("ps", &["-o", "command=", "-p", pid_str])
        .is_some_and(|cmd| cmd.contains("mailbox_daemon.py"))
}

fn wait_for_daemon_exit(tracker: &Tracker<'_>, pid_str: &str) -> bool {
    let deadline = Instant::now() + tracker.machine.stop_timeout;
    loop {
        if !is_mail_daemon_alive(tracker, pid_str) {
            return true;
        }
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        thread::sleep(
            tracker
                .machine
                .stop_poll
                .min(deadline.saturating_duration_since(now)),
        );
    }
}

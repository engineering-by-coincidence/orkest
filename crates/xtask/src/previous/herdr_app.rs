//! Migrating layouts, keybindings, programs and mods inside `~/.config/herdr-app`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::copies::Tracker;
use super::json::{self, Node, PathState};
use super::move_away::mentions;
use crate::install::Log;

const MOD_RENAMES: [(&str, &str); 10] = [
    ("orkest", "ork"),
    ("orkest-pane", "ork-pane"),
    ("orkest-tabs", "ork-tabs"),
    ("orkest-side", "sheet-side"),
    ("amp-orkest", "ork-amp"),
    ("amp-pane", "ork-amp-pane"),
    ("amp-side", "ork-amp-side"),
    ("amp-tabs", "ork-amp-tabs"),
    ("amp-deck", "ork-amp-deck"),
    ("amp-toast", "ork-amp-toast"),
];

const THEME_RENAMES: [(&str, &str); 3] = [
    ("winamp-silver", "ork-amp-silver"),
    ("winamp-subtle", "ork-amp-subtle"),
    ("winamp-amber", "ork-amp-amber"),
];

const OLD_PROGRAMS: [&str; 4] = ["ork-claude", "ork-codex", "ork-agy", "ork-opencode"];

pub(super) fn migrate(tracker: &mut Tracker<'_>, log: &mut Log) {
    let herdr_app = tracker.machine.home.join(".config/herdr-app");
    if !herdr_app.is_dir() {
        return;
    }
    let layouts_ok = migrate_layouts(tracker, log, &herdr_app);
    let keys_ok = migrate_keys(tracker, log);
    migrate_programs(tracker, log);
    if layouts_ok && keys_ok {
        remove_old_mods(tracker, log, &herdr_app);
    } else {
        log.problem(
            "~/.config/herdr-app/mods: kept the previous mods because a layout or keys.json could not be changed",
        );
    }
}

fn migrate_layouts(tracker: &mut Tracker<'_>, log: &mut Log, herdr_app: &Path) -> bool {
    let layouts_dir = herdr_app.join("layouts");
    let state_dir = layouts_dir.join(".state");
    let files = sorted_json_files(&layouts_dir);
    let mut seen_states = BTreeSet::new();
    let mut all_ok = true;
    for path in files {
        let Some(rel) = tracker.rel_of(&path) else {
            continue;
        };
        if !tracker.edit_file(log, &rel, edit_layout_json) {
            all_ok = false;
        }
        if let Some(fname) = path.file_name() {
            let state_path = state_dir.join(fname);
            seen_states.insert(state_path.clone());
            if !move_saved_layout_state(tracker, log, &state_path) {
                all_ok = false;
            }
        }
    }
    for state_path in sorted_json_files(&state_dir) {
        if !seen_states.contains(&state_path) && !move_saved_layout_state(tracker, log, &state_path)
        {
            all_ok = false;
        }
    }
    all_ok
}

fn sorted_json_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .filter(|p| p.file_name().and_then(|n| n.to_str()) != Some(".orkest-managed.json"))
        .collect();
    files.sort();
    files
}

fn move_saved_layout_state(tracker: &mut Tracker<'_>, log: &mut Log, state_path: &Path) -> bool {
    if fs::symlink_metadata(state_path).is_err() {
        return true;
    }
    let Ok(text) = fs::read_to_string(state_path) else {
        log.problem(&format!(
            "{}: could not read file",
            tracker.tilde_of(state_path)
        ));
        return false;
    };
    if !saved_state_names_old_mod(&text) {
        return true;
    }
    let Some(rel) = tracker.rel_of(state_path) else {
        return true;
    };
    tracker.move_away(log, &rel)
}

fn saved_state_names_old_mod(text: &str) -> bool {
    match json::parse(text) {
        Some(root) => node_names_old_mod(&root, 0, None),
        None => MOD_RENAMES
            .iter()
            .any(|(old, _)| text.contains(&format!("\"{old}\""))),
    }
}

fn node_names_old_mod(node: &Node, depth: usize, key: Option<&str>) -> bool {
    if depth > 0 && key.is_some_and(|k| map_mod(k).is_some()) {
        return true;
    }
    match node {
        Node::String(_, val) => {
            let is_mod_ref = matches!(key, Some("mod" | "toast"))
                || (depth > 0 && matches!(key, Some("id" | "active") | None));
            (is_mod_ref && map_mod(val).is_some()) || map_key_command(val).is_some()
        }
        Node::Primitive(_) => false,
        Node::Array(c) => c
            .entries
            .iter()
            .any(|e| node_names_old_mod(&e.val, depth + 1, None)),
        Node::Object(c) => {
            let next = depth + usize::from(key.is_some());
            c.entries
                .iter()
                .any(|e| node_names_old_mod(&e.val, next, e.key.as_deref()))
        }
    }
}

fn edit_layout_json(text: &str) -> Result<Option<(String, Vec<String>)>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    if !json::is_valid_object(text) {
        return Err("invalid JSON".to_owned());
    }
    let names_old_mod = json::any_string(text, |depth, key, val| {
        let is_mod_ref = matches!(key, Some("mod" | "toast"))
            || (depth > 0 && matches!(key, Some("id" | "active")));
        is_mod_ref && map_mod(val).is_some()
    })
    .ok_or_else(|| "invalid JSON".to_owned())?;
    if !names_old_mod {
        return Ok(None);
    }
    let (after, keys) =
        json::replace_strings(text, map_common_value).ok_or_else(|| "invalid JSON".to_owned())?;
    Ok((!keys.is_empty()).then_some((after, Vec::new())))
}

fn migrate_keys(tracker: &mut Tracker<'_>, log: &mut Log) -> bool {
    tracker.edit_file(log, Path::new(".config/herdr-app/keys.json"), |text| {
        if text.trim().is_empty() {
            return Ok(None);
        }
        if !json::is_valid_object(text) {
            return Err("invalid JSON".to_owned());
        }
        let (after, keys) = json::replace_strings(text, |depth, key, val| {
            map_common_value(depth, key, val).or_else(|| map_key_command(val))
        })
        .ok_or_else(|| "invalid JSON".to_owned())?;
        Ok((!keys.is_empty()).then_some((after, Vec::new())))
    })
}

fn migrate_programs(tracker: &mut Tracker<'_>, log: &mut Log) {
    tracker.edit_file(log, Path::new(".config/herdr-app/programs.json"), |text| {
        if text.trim().is_empty() {
            return Ok(None);
        }
        if !json::is_valid_object(text) {
            return Err("invalid JSON".to_owned());
        }
        if json::check_container(text, &["programs"], true) != PathState::Found {
            return Ok(None);
        }
        let (after, names) = json::cut_at(text, &["programs"], |key, raw_val| {
            OLD_PROGRAMS.contains(&key) && run_starts_with_ork(raw_val)
        })
        .ok_or_else(|| "invalid JSON".to_owned())?;
        if names.is_empty() {
            return Ok(None);
        }
        let labels = names.into_iter().map(|n| format!("programs.{n}")).collect();
        Ok(Some((after, labels)))
    });
}

fn remove_old_mods(tracker: &mut Tracker<'_>, log: &mut Log, herdr_app: &Path) {
    for (old_mod, _) in MOD_RENAMES {
        let mod_dir = herdr_app.join("mods").join(old_mod);
        if is_previous_mod_dir(&mod_dir)
            && let Some(rel) = tracker.rel_of(&mod_dir)
        {
            tracker.move_away(log, &rel);
        }
    }
    tracker.move_away(
        log,
        Path::new(".config/herdr-app/mods/.orkest-managed.json"),
    );
    tracker.move_away(
        log,
        Path::new(".config/herdr-app/layouts/.orkest-managed.json"),
    );
}

fn is_previous_mod_dir(dir: &Path) -> bool {
    if !fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_dir()) {
        return false;
    }
    if fs::symlink_metadata(dir.join(".orkest-managed.json")).is_ok() {
        return true;
    }
    dir_has_js_mentioning_tool(dir)
}

fn dir_has_js_mentioning_tool(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_dir() && dir_has_js_mentioning_tool(&path) {
            return true;
        }
        if meta.file_type().is_file()
            && path.extension().and_then(|e| e.to_str()) == Some("js")
            && fs::read_to_string(&path).is_ok_and(|t| mentions(&t))
        {
            return true;
        }
    }
    false
}

fn map_mod(name: &str) -> Option<&'static str> {
    MOD_RENAMES
        .iter()
        .find(|(old, _)| *old == name)
        .map(|(_, new)| *new)
}

fn map_theme(name: &str) -> Option<&'static str> {
    THEME_RENAMES
        .iter()
        .find(|(old, _)| *old == name)
        .map(|(_, new)| *new)
}

fn map_common_value(depth: usize, key: Option<&str>, val: &str) -> Option<String> {
    match key? {
        "mod" | "toast" => map_mod(val).map(str::to_owned),
        "active" => (val == "orkest").then(|| "ork".to_owned()),
        "id" if depth > 0 => (val == "orkest").then(|| "ork".to_owned()),
        "theme" | "light" | "dark" => map_theme(val).map(str::to_owned),
        _ => None,
    }
}

fn map_key_command(val: &str) -> Option<String> {
    if let Some(old_mod) = val.strip_prefix("mod.open:") {
        let new_mod = map_mod(old_mod)?;
        return Some(format!("mod.open:{new_mod}"));
    }
    let (old_mod, command) = val.split_once('.')?;
    if command.is_empty() {
        return None;
    }
    let new_mod = map_mod(old_mod)?;
    Some(format!("{new_mod}.{command}"))
}

fn run_starts_with_ork(raw_program: &str) -> bool {
    if let Some(cmd) = json::string_at(raw_program, &["run"]) {
        return cmd == "ork" || cmd.starts_with("ork ") || cmd.starts_with("ork\t");
    }
    json::string_array_at(raw_program, &["run"])
        .is_some_and(|args| args.first().is_some_and(|first| first == "ork"))
}

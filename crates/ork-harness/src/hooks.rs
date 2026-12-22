//! The hook of ork among the hooks of a harness: text of a configuration file in, new text out.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;
use serde_json::{Result, Value, json};

use crate::Harness;
use crate::event::BEFORE_TOOL;
use crate::json::{self, Layout, Members};

/// Seconds after which the harness carries on without an answer. Only a machine that is very busy
/// comes near it, and that is when the gate matters most.
const TIMEOUT: u32 = 10;

/// Part of the command of the gate that this one replaces. Two gates cannot see each other's
/// queue, so the old one goes when this one comes in.
const PREVIOUS_GATE: &str = "/ork-fast gate-hook --harness ";

/// The names an ork can be installed under. The second one is for the time beside the previous tool.
const NAMES: [&str; 2] = ["ork", "ork2"];

#[derive(Serialize)]
struct Group<'a> {
    matcher: &'a str,
    hooks: [Hook<'a>; 1],
}

#[derive(Serialize)]
struct Hook<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    command: &'a str,
    timeout: u32,
}

/// Puts the hook in, where an earlier one or the previous gate was if there is one.
pub(crate) fn install(harness: Harness, text: &str, command: &str) -> Result<String> {
    let group = Group {
        matcher: harness.shell_tool(),
        hooks: [Hook {
            kind: "command",
            command,
            timeout: TIMEOUT,
        }],
    };
    let group = Layout::of(text).value(3, &group)?;
    let goes = |other: &str| is_ours(harness, other, command) || other.contains(PREVIOUS_GATE);
    edit(harness, text, goes, Some(group))
}

/// Takes the hook out and leaves everything else as it was.
pub(crate) fn remove(harness: Harness, text: &str, command: &str) -> Result<String> {
    edit(
        harness,
        text,
        |other| is_ours(harness, other, command),
        None,
    )
}

/// True when the user has switched the hook off in the file that holds it.
pub(crate) fn is_off(harness: Harness, text: &str) -> bool {
    let root: Value = serde_json::from_str(text).unwrap_or_default();
    match harness {
        Harness::ClaudeCode => root.get("disableAllHooks") == Some(&json!(true)),
        Harness::Codex => false,
        Harness::Antigravity => root.pointer("/ork/enabled") == Some(&json!(false)),
    }
}

/// Changes the groups of hooks that a harness calls before a tool runs.
fn edit(
    harness: Harness,
    text: &str,
    goes: impl Fn(&str) -> bool,
    new: Option<String>,
) -> Result<String> {
    // Antigravity has named groups of hooks, one level above the events. One of them is ours.
    let holder = match harness {
        Harness::ClaudeCode | Harness::Codex => "hooks",
        Harness::Antigravity => "ork",
    };
    let layout = Layout::of(text);
    let mut root = Members::of(text)?;
    if new.is_some() && harness == Harness::Antigravity {
        root.retain(|_, group| !is_previous_gate(group));
    }
    let mut events = Members::of(root.get(holder).unwrap_or("{}"))?;
    let before = json::items(events.get(BEFORE_TOOL).unwrap_or("[]"))?;
    let is_removal = new.is_none();
    let groups = replace(harness, &layout, &before, goes, new)?;
    if is_removal && groups == before {
        return Ok(text.to_owned());
    }
    events.set(BEFORE_TOOL, layout.array(2, &groups));
    events.retain(|name, _| name != BEFORE_TOOL || !groups.is_empty());
    root.set(holder, layout.object(1, &events)?);
    root.retain(|name, _| name != holder || !events.is_empty());
    layout.object(0, &root)
}

/// Takes out the hooks whose command matches, and puts the new group where the first of them was,
/// or else at the end.
fn replace(
    harness: Harness,
    layout: &Layout<'_>,
    groups: &[String],
    goes: impl Fn(&str) -> bool,
    mut new: Option<String>,
) -> Result<Vec<String>> {
    let mut kept = Vec::new();
    for text in groups {
        let mut group: Value = serde_json::from_str(text)?;
        let hooks = group.get_mut("hooks").and_then(Value::as_array_mut);
        let (before, after) = hooks.map_or((0, 0), |hooks| {
            let before = hooks.len();
            hooks.retain(|hook| !command_of(hook).is_some_and(&goes));
            (before, hooks.len())
        });
        kept.push(match after {
            _ if after == before => Some(text.clone()),
            0 => new.take(),
            _ => Some(layout.value(3, &group)?),
        });
    }
    kept.extend(new.map(Some));
    if harness == Harness::Codex {
        // It trusts a hook by its place in the file, so the ones that follow must not move up.
        while kept.pop_if(|group| group.is_none()).is_some() {}
        let empty = layout.value(3, &json!({ "hooks": [] }))?;
        for group in &mut kept {
            group.get_or_insert_with(|| empty.clone());
        }
    }
    Ok(kept.into_iter().flatten().collect())
}

/// What the harness runs: this program, told which harness it is that calls.
pub(crate) fn command(harness: Harness, program: &Path) -> String {
    let path = program.to_string_lossy();
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || "/._-+".contains(letter);
    let path = if path.chars().all(is_plain) {
        path.into_owned()
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    };
    format!("{path} hook {}", harness.name())
}

/// True for the hook of an ork, wherever that was and under either name.
fn is_ours(harness: Harness, command: &str, own: &str) -> bool {
    let program = command
        .strip_suffix(harness.name())
        .and_then(|rest| rest.strip_suffix(" hook "))
        .and_then(|program| program.trim_end_matches('\'').rsplit('/').next());
    command == own || program.is_some_and(|name| NAMES.contains(&name))
}

/// True for a named group that holds the previous gate and nothing else.
fn is_previous_gate(group: &str) -> bool {
    let events: BTreeMap<String, Value> = serde_json::from_str(group).unwrap_or_default();
    let entries = events.values().filter_map(Value::as_array).flatten();
    // Some events list their hooks directly, others in groups with a matcher.
    let hooks: Vec<&Value> = entries
        .flat_map(|entry| match entry.get("hooks").and_then(Value::as_array) {
            Some(hooks) => hooks.iter().collect(),
            None => vec![entry],
        })
        .collect();
    let is_gate = |hook: &&Value| command_of(hook).is_some_and(|it| it.contains(PREVIOUS_GATE));
    !hooks.is_empty() && hooks.iter().all(is_gate)
}

fn command_of(hook: &Value) -> Option<&str> {
    hook.get("command")?.as_str()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::{Value, json};

    use super::{command, install, is_off, is_ours, is_previous_gate, remove};
    use crate::Harness::{self, Antigravity, ClaudeCode, Codex};

    const COMMAND: &str = "/bin/ork2 hook codex";

    fn group(command: &str) -> Value {
        json!({ "matcher": "Bash", "hooks": [{ "type": "command", "command": command, "timeout": 10 }] })
    }

    /// The groups before a tool call, after an edit of a file that has these.
    fn groups(
        edit: fn(Harness, &str, &str) -> serde_json::Result<String>,
        harness: Harness,
        before: &[Value],
    ) -> Vec<Value> {
        let file = json!({ "hooks": { "PreToolUse": before } }).to_string();
        let file: Value = serde_json::from_str(&edit(harness, &file, COMMAND).unwrap()).unwrap();
        let groups = file.pointer("/hooks/PreToolUse").and_then(Value::as_array);
        groups.cloned().unwrap_or_default()
    }

    #[test]
    fn a_hook_goes_where_the_one_it_replaces_was() {
        let previous = group("/cache/ork-fast gate-hook --harness codex");
        let (other, ours) = (group("other"), group(COMMAND));
        let renamed = group("/old/ork hook codex");
        for (before, after) in [
            (vec![], vec![&ours]),
            (vec![&other], vec![&other, &ours]),
            (vec![&previous, &other], vec![&ours, &other]),
            (vec![&renamed, &other], vec![&ours, &other]),
            (vec![&other, &ours], vec![&other, &ours]),
        ] {
            let before: Vec<_> = before.into_iter().cloned().collect();
            let result = groups(install, Codex, &before);
            assert_eq!(result.iter().collect::<Vec<_>>(), after);
        }
    }

    #[test]
    fn a_codex_hook_keeps_its_place_when_one_before_it_goes() {
        let (other, ours) = (group("other"), group(COMMAND));
        let before = [ours.clone(), other.clone(), ours];
        let empty = json!({ "hooks": [] });
        assert_eq!(groups(remove, Codex, &before), [empty, other.clone()]);
        assert_eq!(groups(remove, ClaudeCode, &before), [other]);
    }

    #[test]
    fn a_group_shared_with_another_hook_loses_only_ours() {
        let hook = |command: &str| json!({ "command": command });
        let shared = json!({ "matcher": "*", "hooks": [hook("other"), hook(COMMAND)] });
        let rest = json!({ "matcher": "*", "hooks": [hook("other")] });
        let shared = [shared];
        assert_eq!(
            groups(install, Codex, &shared),
            [rest.clone(), group(COMMAND)]
        );
        assert_eq!(groups(remove, Codex, &shared), [rest]);
    }

    #[test]
    fn the_hook_of_an_ork_is_known_wherever_it_was() {
        for command in [
            "/usr/local/bin/ork hook codex",
            "'/my tools/ork2' hook codex",
            "/elsewhere/my-tool hook codex",
        ] {
            assert!(
                is_ours(Codex, command, "/elsewhere/my-tool hook codex"),
                "{command}"
            );
        }
        for command in [
            "/bin/ork hook claude-code", "/bin/other hook codex", "/bin/ork-audit hook codex",
            "ork gate", "",
        ] {
            assert!(!is_ours(Codex, command, COMMAND), "{command}");
        }
    }

    #[test]
    fn a_path_that_a_shell_would_split_is_quoted() {
        for (path, expected) in [
            ("/usr/local/bin/ork2", "/usr/local/bin/ork2 hook codex"),
            ("/my tools/ork", "'/my tools/ork' hook codex"),
            ("/it's/ork", r"'/it'\''s/ork' hook codex"),
        ] {
            let command = command(Codex, Path::new(path));
            assert_eq!(command, expected);
            assert!(is_ours(Codex, &command, ""));
        }
    }

    #[test]
    fn a_file_without_the_hook_stays_the_same_when_it_is_removed() {
        for file in [
            "{}",
            r#"{ "hooks": {}, "ork": {} }"#,
            r#"{ "hooks": { "PreToolUse": [] } }"#,
            r#"{ "hooks": { "PreToolUse": [ {"hooks":[]} ] } }"#,
        ] {
            for harness in Harness::ALL {
                assert_eq!(remove(harness, file, COMMAND).unwrap(), file, "{harness:?}");
            }
        }
    }

    #[test]
    fn what_a_user_adds_beside_the_hook_stays() {
        let file = r#"{"ork":{"Stop":[{"command":"mine"}],"enabled":false},"other":{}}"#;
        let same = |text: &str| {
            let value: Value = serde_json::from_str(text).unwrap();
            value.to_string()
        };
        assert!(is_off(Antigravity, file));
        let installed = install(Antigravity, file, COMMAND).unwrap();
        assert!(installed.contains(COMMAND) && installed.contains("mine"));
        let removed = remove(Antigravity, &installed, COMMAND).unwrap();
        assert_eq!(same(&removed), same(file));
    }

    #[test]
    fn a_file_of_another_shape_is_an_error() {
        for file in [
            "[]",
            "3",
            r#"{ "hooks": [] }"#,
            r#"{ "hooks": { "PreToolUse": {} } }"#,
        ] {
            assert!(install(Codex, file, COMMAND).is_err(), "{file}");
        }
        assert!(install(Antigravity, "[]", COMMAND).is_err());
    }

    #[test]
    fn a_named_group_is_the_previous_gate_only_as_a_whole() {
        let gate = json!({ "command": "exec /cache/ork-fast gate-hook --harness gemini" });
        let other = json!({ "command": "other" });
        let grouped = |hooks: &[&Value]| json!([{ "matcher": "run_command", "hooks": hooks }]);
        for (group, expected) in [
            (json!({ "PreToolUse": grouped(&[&gate]) }), true),
            (json!({ "PreToolUse": grouped(&[&gate, &other]) }), false),
            (
                json!({ "PreToolUse": grouped(&[&gate]), "Stop": [other] }),
                false,
            ),
            (json!({ "enabled": false }), false),
        ] {
            assert_eq!(is_previous_gate(&group.to_string()), expected, "{group}");
        }
    }
}

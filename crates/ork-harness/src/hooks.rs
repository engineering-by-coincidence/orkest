//! The hooks of ork among those of a harness: text of a configuration file in, new text out.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;
use serde_json::{Result, Value, json};

use crate::Harness;
use crate::event::BEFORE_TOOL;
use crate::json::{self, Layout, Members};

/// Seconds after which a harness no longer waits for the answer before a command. That takes a few
/// milliseconds, but macOS can hold up any program while it checks others that are new, and Claude Code
/// has refused a command when this ran out.
const TIMEOUT_BEFORE_TOOL: u32 = 60;

/// Seconds after which it carries on without an answer to anything else.
const TIMEOUT: u32 = 10;

/// The most that Codex allows when a turn is interrupted or a session ends.
const SHORT_TIMEOUT: u32 = 3;

/// Parts of the commands of the hooks that these replace. Two gates cannot see each other's queue, and
/// two mailboxes split the mail, so the old ones go when these come in.
const PREVIOUS: [&str; 4] = [
    "/ork-fast gate-hook --harness ",
    "/ork-fast mailbox-hook --harness ",
    "/gate.py hook --harness ",
    "/peer_mailbox.py hook --harness ",
];

/// The member of the file of Claude Code and Codex that holds the hooks.
const HOOKS: &str = "hooks";

/// The names an ork can be installed under. The second one is for the time beside the previous tool.
const NAMES: [&str; 2] = ["ork", "ork2"];

#[derive(Serialize)]
struct Group<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    matcher: Option<String>,
    hooks: [Hook<'a>; 1],
}

#[derive(Serialize)]
struct Hook<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    command: &'a str,
    timeout: u32,
}

/// Puts the hooks in, each where an earlier one was if there is one, and takes the previous ones out.
pub(crate) fn install(harness: Harness, text: &str, command: &str) -> Result<String> {
    let text = without_previous(harness, text)?;
    let goes = |other: &str| is_ours(harness, other, command);
    edit(harness, &text, harness.events(), goes, Some(command))
}

/// Takes the hooks out and leaves everything else as it was.
pub(crate) fn remove(harness: Harness, text: &str, command: &str) -> Result<String> {
    let goes = |other: &str| is_ours(harness, other, command);
    edit(harness, text, harness.events(), goes, None)
}

/// The text without the hooks of the previous tool, which has some for events that ork has none for.
fn without_previous(harness: Harness, text: &str) -> Result<String> {
    let mut root = Members::of(text)?;
    if harness == Harness::Antigravity {
        root.retain(|_, group| !is_previous_group(group));
        return Layout::of(text).object(0, &root);
    }
    let events = Members::of(root.get(HOOKS).unwrap_or("{}"))?;
    let events: Vec<_> = events.names().collect();
    edit(harness, text, &events, is_previous, None)
}

/// The hook for one event, in the form that its harness reads.
fn entry(harness: Harness, event: &str, command: &str, layout: &Layout<'_>) -> Result<String> {
    let timeout = match (harness, event) {
        (_, BEFORE_TOOL) => TIMEOUT_BEFORE_TOOL,
        (Harness::Codex, "Interrupt" | "SessionEnd") => SHORT_TIMEOUT,
        _ => TIMEOUT,
    };
    let hook = Hook {
        kind: "command",
        command,
        timeout,
    };
    let matcher = (event == BEFORE_TOOL).then(|| harness.matcher());
    if harness == Harness::Antigravity && matcher.is_none() {
        return layout.value(3, &hook);
    }
    let hooks = [hook];
    layout.value(3, &Group { matcher, hooks })
}

/// True when the user has switched the hooks off in the file that holds them.
pub(crate) fn is_off(harness: Harness, text: &str) -> bool {
    let root: Value = serde_json::from_str(text).unwrap_or_default();
    match harness {
        Harness::ClaudeCode => root.get("disableAllHooks") == Some(&json!(true)),
        Harness::Codex => false,
        Harness::Antigravity => root.pointer("/ork/enabled") == Some(&json!(false)),
    }
}

/// Takes out the hooks for these events whose command matches, and puts in those for the new command.
fn edit(
    harness: Harness,
    text: &str,
    names: &[&str],
    goes: impl Fn(&str) -> bool,
    new: Option<&str>,
) -> Result<String> {
    // Antigravity has named groups of hooks, one level above the events. One of them is ours.
    let holder = match harness {
        Harness::ClaudeCode | Harness::Codex => HOOKS,
        Harness::Antigravity => "ork",
    };
    let layout = Layout::of(text);
    let mut root = Members::of(text)?;
    let mut events = Members::of(root.get(holder).unwrap_or("{}"))?;
    let mut is_changed = new.is_some();
    for event in names {
        let before = json::items(events.get(event).unwrap_or("[]"))?;
        let new = new.map(|command| entry(harness, event, command, &layout));
        let after = replace(harness, &layout, &before, &goes, new.transpose()?)?;
        if after != before {
            is_changed = true;
            events.set(event, layout.array(2, &after));
            events.retain(|name, _| name != *event || !after.is_empty());
        }
    }
    if !is_changed {
        return Ok(text.to_owned());
    }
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
        // For some events, Antigravity has hooks where the others have groups of them.
        let is_hook = command_of(&group).is_some_and(&goes);
        let hooks = group.get_mut("hooks").and_then(Value::as_array_mut);
        let (before, after) = hooks.map_or((usize::from(is_hook), 0), |hooks| {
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
///
/// A shell reads this. `exec` makes it become ork, so that the parent process of ork is the harness.
/// Some shells would stay in between and end right after, and the session would seem gone.
pub(crate) fn command(harness: Harness, program: &Path) -> String {
    let path = one_word(&program.to_string_lossy());
    format!("exec {path} hook {}", harness.name())
}

/// A path as a shell reads it, which would split some.
fn one_word(path: &str) -> String {
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || "/._-+".contains(letter);
    if path.chars().all(is_plain) {
        return path.to_owned();
    }
    format!("'{}'", path.replace('\'', r"'\''"))
}

/// True for the hook of an ork, wherever that was and under either name. The command of another program
/// can have such a hook at its end.
fn is_ours(harness: Harness, command: &str, own: &str) -> bool {
    let is_ork = |program: &str| {
        let path = program.trim_matches('\'').replace(r"'\''", "'");
        let name = path.rsplit('/').next();
        name.is_some_and(|name| NAMES.contains(&name)) && one_word(&path) == program
    };
    let program = command
        .strip_suffix(harness.name())
        .and_then(|rest| rest.strip_suffix(" hook "))
        .map(|start| start.strip_prefix("exec ").unwrap_or(start));
    command == own || program.is_some_and(is_ork)
}

/// True for the hook of the previous tool that does something which ork does now.
fn is_previous(command: &str) -> bool {
    // Its path can be in quotes.
    let command = command.replace("' ", " ").replace("\" ", " ");
    PREVIOUS.iter().any(|part| command.contains(part))
}

/// True for a named group that holds such hooks and nothing else.
fn is_previous_group(group: &str) -> bool {
    let events: BTreeMap<String, Value> = serde_json::from_str(group).unwrap_or_default();
    let entries = events.values().filter_map(Value::as_array).flatten();
    // Some events list their hooks directly, others in groups with a matcher.
    let hooks: Vec<&Value> = entries
        .flat_map(|entry| match entry.get("hooks").and_then(Value::as_array) {
            Some(hooks) => hooks.iter().collect(),
            None => vec![entry],
        })
        .collect();
    let mut commands = hooks.iter().map(|hook| command_of(hook));
    !hooks.is_empty() && commands.all(|command| command.is_some_and(is_previous))
}

fn command_of(hook: &Value) -> Option<&str> {
    hook.get("command")?.as_str()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::{Value, json};

    use super::{command, install, is_off, is_ours, is_previous_group, remove};
    use crate::Harness::{self, Antigravity, ClaudeCode, Codex};

    const COMMAND: &str = "exec /bin/ork2 hook codex";

    fn group(command: &str) -> Value {
        let hook = json!({ "type": "command", "command": command, "timeout": 60 });
        json!({ "matcher": Codex.matcher(), "hooks": [hook] })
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
        let quoted = group("'/my cache/ork-fast' gate-hook --harness codex");
        let py_gate = group("python3 /old/scripts/gate.py hook --harness codex");
        let py_mail = group("python3 '/my scripts/peer_mailbox.py' hook --harness codex");
        let (other, ours) = (group("other"), group(COMMAND));
        let renamed = group("/old/ork hook codex");
        let empty = json!({ "hooks": [] });
        for (before, after) in [
            (vec![], vec![&ours]),
            (vec![&other], vec![&other, &ours]),
            (vec![&renamed, &other], vec![&ours, &other]),
            (vec![&other, &ours], vec![&other, &ours]),
            // Codex would no longer trust a hook that has moved up.
            (vec![&previous, &other], vec![&empty, &other, &ours]),
            (vec![&previous, &ours], vec![&empty, &ours]),
            (vec![&previous], vec![&ours]),
            (vec![&quoted], vec![&ours]),
            (vec![&py_gate], vec![&ours]),
            (vec![&py_mail, &other], vec![&empty, &other, &ours]),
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
    fn antigravity_has_hooks_without_a_group_for_some_events() {
        let hook = |command: &str| json!({ "type": "command", "command": command, "timeout": 10 });
        let (other, old) = (hook("other"), hook("/old/ork hook antigravity"));
        let file = json!({ "ork": { "Stop": [old, other] } }).to_string();
        let own = "/bin/ork2 hook antigravity";
        let hooks = |text: &str| {
            let file: Value = serde_json::from_str(text).unwrap();
            file.pointer("/ork/Stop").cloned()
        };
        let installed = install(Antigravity, &file, own).unwrap();
        assert_eq!(hooks(&installed), Some(json!([hook(own), other])));
        let removed = remove(Antigravity, &installed, own).unwrap();
        assert_eq!(hooks(&removed), Some(json!([other])));
    }

    #[test]
    fn the_hook_of_an_ork_is_known_wherever_it_was() {
        for command in [
            "/usr/local/bin/ork hook codex",
            "exec /usr/local/bin/ork hook codex",
            "exec '/my tools/ork2' hook codex",
            "/elsewhere/my-tool hook codex",
        ] {
            assert!(
                is_ours(Codex, command, "/elsewhere/my-tool hook codex"),
                "{command}"
            );
        }
        for command in [
            "/bin/ork hook claude-code",
            "/bin/other hook codex",
            "/bin/ork-audit hook codex",
            "audit /bin/ork hook codex",
            "'audit' '/bin/ork' hook codex",
            "ork gate",
            "",
        ] {
            assert!(!is_ours(Codex, command, COMMAND), "{command}");
        }
    }

    #[test]
    fn a_path_that_a_shell_would_split_is_quoted() {
        for (path, expected) in [
            ("/usr/local/bin/ork2", "exec /usr/local/bin/ork2 hook codex"),
            ("/my tools/ork", "exec '/my tools/ork' hook codex"),
            ("/it's/ork", r"exec '/it'\''s/ork' hook codex"),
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
    fn a_named_group_belongs_to_the_previous_tool_only_as_a_whole() {
        let gate = json!({ "command": "exec /cache/ork-fast gate-hook --harness gemini" });
        let mail =
            json!({ "command": "/cache/ork-fast mailbox-hook --harness gemini --event Stop" });
        let py_gate = json!({ "command": "python3 /old/gate.py hook --harness gemini" });
        let py_mail = json!({
            "command": "python3 \"/old dir/peer_mailbox.py\" hook --harness gemini --event Stop"
        });
        let other = json!({ "command": "other" });
        let grouped = |hooks: &[&Value]| json!([{ "matcher": "run_command", "hooks": hooks }]);
        for (group, expected) in [
            (json!({ "PreToolUse": grouped(&[&gate]) }), true),
            (json!({ "PreInvocation": [mail], "Stop": [mail] }), true),
            (
                json!({ "PreToolUse": grouped(&[&py_gate]), "Stop": [py_mail] }),
                true,
            ),
            (json!({ "PreToolUse": grouped(&[&gate, &other]) }), false),
            (
                json!({ "PreToolUse": grouped(&[&gate]), "Stop": [other] }),
                false,
            ),
            (json!({ "enabled": false }), false),
        ] {
            assert_eq!(is_previous_group(&group.to_string()), expected, "{group}");
        }
    }
}

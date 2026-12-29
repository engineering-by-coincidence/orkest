//! Rules about the shape of the repository that no compiler checks.
//!
//! Every limit is a constant in this file, so raising one is a visible change.

use std::fs;
use std::path::Path;

use crate::console::say;
use crate::context::Context;
use crate::process;

/// Longest source file, in Rust or in a host application's language.
const MAX_SOURCE_LINES: usize = 500;

/// Longest Markdown file: documentation says what the reader needs, once.
const MAX_MARKDOWN_LINES: usize = 200;

/// All shipped Rust: every src directory under crates, except xtask.
const MAX_PRODUCT_LINES: usize = 24_000;

/// Everything under adapters. The Herdr plugin draws a user interface, which the host only takes
/// as JavaScript; what ork knows and does stays in Rust.
const MAX_ADAPTER_LINES: usize = 31_500;

/// Widest line in an adapter source file, in characters.
const MAX_ADAPTER_LINE_CHARS: usize = 140;

/// Everything allowed at the repository root.
const TOP_LEVEL: &[&str] = &[
    ".cargo", ".editorconfig", ".gitattributes", ".githooks", ".github", ".gitignore", "AGENTS.md",
    "CLAUDE.md", "Cargo.lock", "Cargo.toml", "LICENSE", "README.md", "adapters", "clippy.toml",
    "crates", "deny.toml", "docs", "renovate.json", "rust-toolchain.toml", "rustfmt.toml",
];

/// Languages allowed only under adapters, where a host application loads them.
const FOREIGN_EXTENSIONS: &[&str] = &[
    "bash", "cjs", "go", "js", "jsx", "lua", "mjs", "pl", "py", "qml", "rb", "sh", "swift", "ts",
    "tsx", "zsh",
];

struct WideLines {
    first_line: usize,
    count: usize,
}

/// One file in the repository.
struct Entry {
    path: String,
    lines: usize,
    wide: Option<WideLines>,
}

pub(crate) fn check(context: &Context) -> bool {
    let list = [
        "ls-files", "--cached", "--others", "--exclude-standard", "-z",
    ];
    let Some(listing) = process::capture(context, "git", &list) else {
        say("structure: git could not list the files");
        return false;
    };
    let entries: Vec<Entry> = listing
        .split('\0')
        .filter(|path| !path.is_empty())
        .filter_map(|path| entry(&context.root, path))
        .collect();
    let mut problems = violations(&entries);
    problems.extend(manifests_without_workspace_lints(&context.root, &entries));
    for problem in &problems {
        say(&format!("structure: {problem}"));
    }
    let product = product_lines(&entries);
    say(&format!(
        "structure: {} files, {product} of {MAX_PRODUCT_LINES} product lines",
        entries.len()
    ));
    problems.is_empty()
}

/// Reads one listed file. A path that is listed but already deleted is skipped.
fn entry(root: &Path, path: &str) -> Option<Entry> {
    let bytes = fs::read(root.join(path)).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    Some(Entry {
        path: path.to_owned(),
        lines: line_count(&bytes),
        wide: wide_lines(&text),
    })
}

fn line_count(bytes: &[u8]) -> usize {
    String::from_utf8_lossy(bytes).lines().count()
}

fn wide_lines(text: &str) -> Option<WideLines> {
    let mut first_line = None;
    let mut count = 0;
    for (index, line) in text.lines().enumerate() {
        if line.chars().count() > MAX_ADAPTER_LINE_CHARS {
            if first_line.is_none() {
                first_line = Some(index + 1);
            }
            count += 1;
        }
    }
    Some(WideLines {
        first_line: first_line?,
        count,
    })
}

fn violations(entries: &[Entry]) -> Vec<String> {
    let mut problems: Vec<String> = entries
        .iter()
        .flat_map(|entry| {
            [
                misplaced(entry),
                foreign(entry),
                too_long(entry),
                too_wide(entry),
            ]
        })
        .flatten()
        .collect();
    let budgets = [
        ("product", product_lines(entries), MAX_PRODUCT_LINES),
        ("adapter", adapter_lines(entries), MAX_ADAPTER_LINES),
    ];
    for (kind, total, budget) in budgets {
        if total > budget {
            problems.push(format!("{total} {kind} lines, the budget is {budget}"));
        }
    }
    problems
}

fn misplaced(entry: &Entry) -> Option<String> {
    let first = entry.path.split('/').next().unwrap_or_default();
    (!TOP_LEVEL.contains(&first))
        .then(|| format!("{}: {first} is not an allowed top-level entry", entry.path))
}

fn foreign(entry: &Entry) -> Option<String> {
    let extension = extension(&entry.path)?;
    (FOREIGN_EXTENSIONS.contains(&extension) && !entry.path.starts_with("adapters/"))
        .then(|| format!("{}: .{extension} files belong under adapters/", entry.path))
}

fn too_long(entry: &Entry) -> Option<String> {
    let limit = match extension(&entry.path)? {
        "rs" => MAX_SOURCE_LINES,
        "md" => MAX_MARKDOWN_LINES,
        other if FOREIGN_EXTENSIONS.contains(&other) => MAX_SOURCE_LINES,
        _ => return None,
    };
    (entry.lines > limit).then(|| {
        format!(
            "{}: {} lines, the limit is {limit}",
            entry.path, entry.lines
        )
    })
}

fn too_wide(entry: &Entry) -> Option<String> {
    let extension = extension(&entry.path)?;
    if !entry.path.starts_with("adapters/") || !FOREIGN_EXTENSIONS.contains(&extension) {
        return None;
    }
    let wide = entry.wide.as_ref()?;
    let noun = if wide.count == 1 { "line" } else { "lines" };
    Some(format!(
        "{}: {} {noun} over {MAX_ADAPTER_LINE_CHARS} characters (first on line {})",
        entry.path, wide.count, wide.first_line
    ))
}

fn extension(path: &str) -> Option<&str> {
    Path::new(path).extension()?.to_str()
}

fn product_lines(entries: &[Entry]) -> usize {
    entries
        .iter()
        .filter(|entry| is_product_source(&entry.path))
        .map(|entry| entry.lines)
        .sum()
}

fn adapter_lines(entries: &[Entry]) -> usize {
    entries
        .iter()
        .filter(|entry| entry.path.starts_with("adapters/"))
        .map(|entry| entry.lines)
        .sum()
}

fn is_product_source(path: &str) -> bool {
    path.starts_with("crates/")
        && !path.starts_with("crates/xtask/")
        && path.contains("/src/")
        && extension(path) == Some("rs")
}

/// A crate that does not inherit the workspace lints is silently unchecked.
fn manifests_without_workspace_lints(root: &Path, entries: &[Entry]) -> Vec<String> {
    entries
        .iter()
        .filter(|entry| is_crate_manifest(&entry.path))
        .filter(|entry| {
            fs::read_to_string(root.join(&entry.path))
                .is_ok_and(|manifest| !inherits_workspace_lints(&manifest))
        })
        .map(|entry| format!("{}: add a [lints] table with workspace = true", entry.path))
        .collect()
}

fn is_crate_manifest(path: &str) -> bool {
    path.strip_prefix("crates/")
        .and_then(|rest| rest.strip_suffix("/Cargo.toml"))
        .is_some_and(|name| !name.contains('/'))
}

fn inherits_workspace_lints(manifest: &str) -> bool {
    let mut in_lints = false;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_lints = line == "[lints]";
        } else if in_lints && line.replace(' ', "") == "workspace=true" {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{
        Entry, MAX_ADAPTER_LINE_CHARS, MAX_ADAPTER_LINES, MAX_MARKDOWN_LINES, MAX_PRODUCT_LINES,
        MAX_SOURCE_LINES, inherits_workspace_lints, is_crate_manifest, line_count, violations,
        wide_lines,
    };

    fn entry(path: &str, lines: usize) -> Entry {
        Entry {
            path: path.to_owned(),
            lines,
            wide: None,
        }
    }

    fn entry_with_text(path: &str, text: &str) -> Entry {
        Entry {
            path: path.to_owned(),
            lines: line_count(text.as_bytes()),
            wide: wide_lines(text),
        }
    }

    #[test]
    fn a_well_formed_tree_has_no_violations() {
        let entries = [
            entry("Cargo.toml", 40),
            entry("crates/ork/src/main.rs", MAX_SOURCE_LINES),
            entry("docs/design.md", MAX_MARKDOWN_LINES),
            entry("adapters/host/panel.js", MAX_SOURCE_LINES),
            entry(".githooks/pre-commit", 3),
        ];
        assert_eq!(violations(&entries), Vec::<String>::new());
    }

    #[test]
    fn an_unknown_top_level_entry_is_reported() {
        let problems = violations(&[entry("scripts/build.toml", 1)]);
        assert_eq!(
            problems,
            ["scripts/build.toml: scripts is not an allowed top-level entry"]
        );
    }

    #[test]
    fn another_language_outside_adapters_is_reported() {
        let problems = violations(&[entry("crates/ork/helper.py", 1)]);
        assert_eq!(
            problems,
            ["crates/ork/helper.py: .py files belong under adapters/"]
        );
    }

    #[test]
    fn long_files_are_reported() {
        let problems = violations(&[
            entry("crates/ork/src/big.rs", 501),
            entry("docs/plan.md", 201),
            entry("adapters/host/panel.js", 501),
        ]);
        assert_eq!(
            problems,
            [
                "crates/ork/src/big.rs: 501 lines, the limit is 500",
                "docs/plan.md: 201 lines, the limit is 200",
                "adapters/host/panel.js: 501 lines, the limit is 500",
            ]
        );
    }

    #[test]
    fn the_product_budget_ignores_tests_and_xtask() {
        let mut entries: Vec<Entry> = (0..MAX_PRODUCT_LINES / MAX_SOURCE_LINES)
            .flat_map(|index| {
                [
                    entry(
                        &format!("crates/ork/src/module_{index}.rs"),
                        MAX_SOURCE_LINES,
                    ),
                    entry(
                        &format!("crates/ork/tests/cli/case_{index}.rs"),
                        MAX_SOURCE_LINES,
                    ),
                    entry(
                        &format!("crates/xtask/src/task_{index}.rs"),
                        MAX_SOURCE_LINES,
                    ),
                ]
            })
            .collect();
        entries.push(entry(
            "crates/ork/src/rest.rs",
            MAX_PRODUCT_LINES % MAX_SOURCE_LINES,
        ));
        assert_eq!(violations(&entries), Vec::<String>::new());
        entries.push(entry("crates/ork/src/over.rs", 1));
        assert_eq!(
            violations(&entries),
            [format!(
                "{} product lines, the budget is {MAX_PRODUCT_LINES}",
                MAX_PRODUCT_LINES + 1
            )]
        );
    }

    #[test]
    fn adapters_have_a_budget_of_their_own() {
        let mut entries: Vec<Entry> = (0..MAX_ADAPTER_LINES / MAX_SOURCE_LINES)
            .map(|index| entry(&format!("adapters/host/part_{index}.js"), MAX_SOURCE_LINES))
            .collect();
        entries.push(entry(
            "adapters/host/rest.js",
            MAX_ADAPTER_LINES % MAX_SOURCE_LINES,
        ));
        assert_eq!(violations(&entries), Vec::<String>::new());
        entries.push(entry("adapters/host/over.js", 1));
        assert_eq!(
            violations(&entries),
            [format!(
                "{} adapter lines, the budget is {MAX_ADAPTER_LINES}",
                MAX_ADAPTER_LINES + 1
            )]
        );
    }

    #[test]
    fn wide_lines_in_adapter_sources_count_characters_and_ignore_assets() {
        let exact_multibyte = "█".repeat(MAX_ADAPTER_LINE_CHARS);
        let over_by_one = "a".repeat(MAX_ADAPTER_LINE_CHARS + 1);
        let entries = [
            entry_with_text("adapters/macos/Model.swift", &exact_multibyte),
            entry_with_text(
                "adapters/plasma/ui.qml",
                &format!("ok\n{exact_multibyte}\n{over_by_one}\nok\n{over_by_one}"),
            ),
            entry_with_text("adapters/macos/run.sh", &over_by_one),
            entry_with_text("adapters/host/icon.svg", &over_by_one.repeat(3)),
            entry_with_text("crates/ork/src/main.rs", &over_by_one),
        ];
        assert_eq!(
            violations(&entries),
            [
                "adapters/plasma/ui.qml: 2 lines over 140 characters (first on line 3)",
                "adapters/macos/run.sh: 1 line over 140 characters (first on line 1)",
            ]
        );
    }

    #[test]
    fn lines_are_counted_with_or_without_a_final_newline() {
        assert_eq!(line_count(b""), 0);
        assert_eq!(line_count(b"one\ntwo\n"), 2);
        assert_eq!(line_count(b"one\ntwo"), 2);
    }

    #[test]
    fn only_manifests_directly_under_crates_are_crate_manifests() {
        assert!(is_crate_manifest("crates/ork/Cargo.toml"));
        assert!(!is_crate_manifest("Cargo.toml"));
        assert!(!is_crate_manifest("crates/ork/tests/fixture/Cargo.toml"));
    }

    #[test]
    fn workspace_lints_must_be_inherited_in_the_lints_table() {
        assert!(inherits_workspace_lints(
            "[package]\nname = \"a\"\n\n[lints]\nworkspace = true\n"
        ));
        assert!(!inherits_workspace_lints(
            "[package]\nversion.workspace = true\n"
        ));
        assert!(!inherits_workspace_lints(
            "[dependencies]\nworkspace = true\n[lints]\n"
        ));
    }
}

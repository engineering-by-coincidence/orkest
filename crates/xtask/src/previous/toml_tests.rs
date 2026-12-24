//! Unit tests for TOML multi-line strings, table-leading comments, and Codex/Herdr edits.

use super::toml::{edit_codex_config, edit_herdr_config};

#[test]
fn codex_config_removes_matching_tables_subtables_and_linked_statusline_feature() {
    let input = "\
model = \"gpt-5\"

[mcp_servers.\"monitor\"]
command = \"/opt/tools/bin/monitor\"
[mcp_servers.monitor.env]
KEY = \"1\"

[mcp_servers.ai-usage]
command = \"/usr/local/bin/other-ai\"
[mcp_servers.ai-usage.env]
KEEP = \"1\"

[mcp_servers.orkest-statusline]
command = \"/cache/ork-fast\"

[tui]
theme = \"dark\"
status_line_provider = \"orkest-statusline\"

[features]
tui_extensions_statusline = true
other = true
";
    let (after, changed) = edit_codex_config(input).unwrap().unwrap();
    assert_eq!(
        changed,
        [
            "mcp_servers.monitor",
            "mcp_servers.orkest-statusline",
            "tui.status_line_provider",
            "features.tui_extensions_statusline"
        ]
    );
    assert_eq!(
        after,
        "\
model = \"gpt-5\"

[mcp_servers.ai-usage]
command = \"/usr/local/bin/other-ai\"
[mcp_servers.ai-usage.env]
KEEP = \"1\"

[tui]
theme = \"dark\"

[features]
other = true
"
    );
}

#[test]
fn codex_feature_stays_when_statusline_provider_is_someone_elses() {
    let input = "\
[tui]
status_line_provider = \"custom-line\"

[features]
tui_extensions_statusline = true
";
    assert_eq!(edit_codex_config(input).unwrap(), None);
    assert_eq!(edit_codex_config("   \n\t\n").unwrap(), None);

    let table_provider = "\
[tui.status_line_provider]
name = \"orkest-statusline\"

[features]
tui_extensions_statusline = true
";
    let (after, _) = edit_codex_config(table_provider).unwrap().unwrap();
    assert_eq!(after, "[features]\n");
}

#[test]
fn multiline_strings_hide_bracketed_lines_and_unclosed_strings_are_rejected() {
    let input = "\
developer_instructions = \"\"\"
Keep these instructions:
[mcp_servers.orkest-statusline]
status_line_provider = \"orkest-statusline\"
# Not a comment above the next table
\"\"\"

literal_prompt = '''
[mcp_servers.monitor]
command = \"/opt/bin/monitor\"
'''

[mcp_servers.orkest-statusline]
command = \"/real/ork-fast\"

[features]
tui_extensions_statusline = true
";
    let (after, changed) = edit_codex_config(input).unwrap().unwrap();
    assert_eq!(changed, ["mcp_servers.orkest-statusline"]);
    assert!(after.contains("[mcp_servers.orkest-statusline]\nstatus_line_provider"));
    assert!(after.contains("command = \"/opt/bin/monitor\""));
    assert!(after.contains("tui_extensions_statusline = true"));
    assert!(!after.contains("/real/ork-fast"));

    for broken in [
        "prompt = \"\"\"\n[tui]\nnever closed\n",
        "prompt = '''\n[tui]\nnever closed\n",
        "name = \"unclosed single line\n[tui]\n",
        "name = 'unclosed literal\n[tui]\n",
        "[unclosed\nx = 1\n",
    ] {
        assert!(edit_codex_config(broken).is_err(), "accepted: {broken}");
    }
}

#[test]
fn comments_directly_above_next_table_stay_while_removed_tables_comments_go() {
    let input = "\
[first]
a = 1

# comment belonging to monitor
# second line for monitor
[mcp_servers.monitor]
command = \"/x/bin/monitor\"

# comment belonging to kept table
# second line for kept table
[kept]
b = 2
";
    let (after, _) = edit_codex_config(input).unwrap().unwrap();
    assert_eq!(
        after,
        "\
[first]
a = 1

# comment belonging to kept table
# second line for kept table
[kept]
b = 2
"
    );

    // Without a blank line between tables, comments still split cleanly at the table boundary.
    let tight = "\
[first]
a = 1
# for monitor
[mcp_servers.monitor]
command = \"/x/bin/monitor\"
# for kept
[kept]
b = 2
";
    let (tight_after, _) = edit_codex_config(tight).unwrap().unwrap();
    assert_eq!(tight_after, "[first]\na = 1\n# for kept\n[kept]\nb = 2\n");
}

#[test]
fn herdr_config_removes_only_matching_commands_and_sole_tab_bar_element() {
    let input = "\
tab_bar_right = [{ label = \"status\", command = \"ork herdr-status\", interval = 5 }]

[[keys.command]]
key = \"ctrl+s\"
command = \"orkest.swarms.toggle\"

[[keys.command]]
key = \"ctrl+m\"
command = \"ork mention\"

[[keys.command]]
key = \"ctrl+p\"
command = \"pane.split\"
";
    let (after, changed) = edit_herdr_config(input).unwrap().unwrap();
    assert_eq!(changed, ["keys.command", "tab_bar_right"]);
    assert_eq!(
        after,
        "[[keys.command]]\nkey = \"ctrl+p\"\ncommand = \"pane.split\"\n"
    );

    let multi_tab =
        "tab_bar_right = [{ command = \"ork herdr-status\" }, { command = \"clock\" }]\n";
    assert_eq!(edit_herdr_config(multi_tab).unwrap(), None);
}

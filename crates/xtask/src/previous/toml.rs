//! Line-oriented TOML edits for Codex and Herdr configuration files, built on `toml_scan`.

use super::toml_scan::{Block, Kind, Line, parse_blocks, unquote_toml_string};

pub(super) fn edit_codex_config(text: &str) -> Result<Option<(String, Vec<String>)>, &'static str> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let mut blocks = parse_blocks(text)?;
    let mut changed = Vec::new();
    let mut removed_status_provider = false;

    let drop_monitor =
        table_command_ends_with(&blocks, &["mcp_servers", "monitor"], "/bin/monitor");
    let drop_ai = table_command_ends_with(&blocks, &["mcp_servers", "ai-usage"], "/bin/ai-usage");
    let drop_provider = table_mentions(
        &blocks,
        &["tui", "status_line_provider"],
        "orkest-statusline",
    );

    blocks.retain(|block| {
        let Some(h) = &block.header else { return true };
        if drop_monitor && is_table_or_subtable(&h.segments, &["mcp_servers", "monitor"]) {
            push_unique(&mut changed, "mcp_servers.monitor");
            return false;
        }
        if drop_ai && is_table_or_subtable(&h.segments, &["mcp_servers", "ai-usage"]) {
            push_unique(&mut changed, "mcp_servers.ai-usage");
            return false;
        }
        if is_table_or_subtable(&h.segments, &["mcp_servers", "orkest-statusline"]) {
            push_unique(&mut changed, "mcp_servers.orkest-statusline");
            return false;
        }
        if drop_provider && is_table_or_subtable(&h.segments, &["tui", "status_line_provider"]) {
            removed_status_provider = true;
            push_unique(&mut changed, "tui.status_line_provider");
            return false;
        }
        true
    });

    if retain_statements(&mut blocks, &["tui"], is_orkest_status_provider) {
        removed_status_provider = true;
        push_unique(&mut changed, "tui.status_line_provider");
    }
    if removed_status_provider
        && retain_statements(&mut blocks, &["features"], is_statusline_feature_true)
    {
        push_unique(&mut changed, "features.tui_extensions_statusline");
    }

    if changed.is_empty() {
        return Ok(None);
    }
    Ok(Some((reassemble(text, &blocks), changed)))
}

pub(super) fn edit_herdr_config(text: &str) -> Result<Option<(String, Vec<String>)>, &'static str> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let mut blocks = parse_blocks(text)?;
    let mut changed = Vec::new();
    let mut drop_all = vec![false; blocks.len()];

    for (idx, block) in blocks.iter().enumerate() {
        let is_target = block.header.as_ref().is_some_and(|h| {
            h.is_array
                && h.segments == ["keys", "command"]
                && block_command_is_previous(&block.lines)
        });
        if !is_target {
            continue;
        }
        push_unique(&mut changed, "keys.command");
        mark_with_subtables(&blocks, &mut drop_all, idx);
    }

    if drop_all.iter().any(|d| *d) {
        let mut flags = drop_all.into_iter();
        blocks.retain(|_| !flags.next().unwrap_or(false));
    }

    for block in &mut blocks {
        if drop_matching_statements(&mut block.lines, is_sole_herdr_status_tab_bar) {
            push_unique(&mut changed, "tab_bar_right");
        }
    }

    if changed.is_empty() {
        return Ok(None);
    }
    Ok(Some((reassemble(text, &blocks), changed)))
}

fn retain_statements(blocks: &mut [Block<'_>], table: &[&str], drop: fn(&str) -> bool) -> bool {
    let mut removed = false;
    for block in blocks {
        if block
            .header
            .as_ref()
            .is_some_and(|h| !h.is_array && h.segments == table)
        {
            removed |= drop_matching_statements(&mut block.lines, drop);
        }
    }
    removed
}

fn drop_matching_statements(lines: &mut Vec<Line<'_>>, drop: fn(&str) -> bool) -> bool {
    let mut kept = Vec::with_capacity(lines.len());
    let mut skipping_continuations = false;
    let mut removed = false;
    for line in lines.drain(..) {
        match &line.kind {
            Kind::Continuation if skipping_continuations => {}
            Kind::Statement(clean) if drop(clean) => {
                skipping_continuations = true;
                removed = true;
            }
            _ => {
                skipping_continuations = false;
                kept.push(line);
            }
        }
    }
    *lines = kept;
    removed
}

fn mark_with_subtables(blocks: &[Block<'_>], drop_all: &mut [bool], idx: usize) {
    if let Some(slot) = drop_all.get_mut(idx) {
        *slot = true;
    }
    for next in idx + 1..blocks.len() {
        let is_sub = blocks
            .get(next)
            .and_then(|b| b.header.as_ref())
            .is_some_and(|h| {
                !h.is_array
                    && h.segments.len() > 2
                    && is_table_or_subtable(&h.segments, &["keys", "command"])
            });
        if is_sub && let Some(slot) = drop_all.get_mut(next) {
            *slot = true;
        } else {
            break;
        }
    }
}

fn push_unique(items: &mut Vec<String>, label: &str) {
    if !items.iter().any(|existing| existing == label) {
        items.push(label.to_owned());
    }
}

fn is_table_or_subtable(segments: &[String], target: &[&str]) -> bool {
    segments.len() >= target.len()
        && segments
            .iter()
            .zip(target.iter())
            .all(|(seg, want)| seg == want)
}

fn table_command_ends_with(blocks: &[Block<'_>], target: &[&str], suffix: &str) -> bool {
    blocks.iter().any(|block| {
        block.header.as_ref().is_some_and(|h| {
            !h.is_array
                && h.segments.len() == target.len()
                && is_table_or_subtable(&h.segments, target)
        }) && statements(&block.lines).any(|clean| {
            key_string_value(clean, "command").is_some_and(|cmd| cmd.ends_with(suffix))
        })
    })
}

fn table_mentions(blocks: &[Block<'_>], target: &[&str], needle: &str) -> bool {
    blocks.iter().any(|block| {
        block
            .header
            .as_ref()
            .is_some_and(|h| !h.is_array && is_table_or_subtable(&h.segments, target))
            && statements(&block.lines).any(|clean| clean.contains(needle))
    })
}

fn block_command_is_previous(lines: &[Line<'_>]) -> bool {
    statements(lines).any(|clean| {
        key_string_value(clean, "command")
            .is_some_and(|cmd| cmd == "orkest.swarms.toggle" || cmd == "ork mention")
    })
}

fn statements<'a>(lines: &'a [Line<'a>]) -> impl Iterator<Item = &'a str> {
    lines.iter().filter_map(|line| match &line.kind {
        Kind::Statement(clean) => Some(clean.as_str()),
        _ => None,
    })
}

fn is_orkest_status_provider(clean: &str) -> bool {
    split_assignment(clean)
        .is_some_and(|(k, v)| k == "status_line_provider" && v.contains("orkest-statusline"))
}

fn is_statusline_feature_true(clean: &str) -> bool {
    split_assignment(clean).is_some_and(|(k, v)| k == "tui_extensions_statusline" && v == "true")
}

fn is_sole_herdr_status_tab_bar(clean: &str) -> bool {
    let Some((key, val)) = split_assignment(clean) else {
        return false;
    };
    if key != "tab_bar_right" {
        return false;
    }
    let Some(inner) = val.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return false;
    };
    let elements = split_top_level(inner);
    let [only] = elements.as_slice() else {
        return false;
    };
    let Some(fields) = only
        .trim()
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
    else {
        return false;
    };
    split_top_level(fields)
        .into_iter()
        .any(|f| key_string_value(f, "command").is_some_and(|c| c == "ork herdr-status"))
}

fn split_top_level(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let (mut parts, mut start, mut idx, mut depth, mut quote) = (Vec::new(), 0, 0, 0_usize, None);
    while let Some(&b) = bytes.get(idx) {
        if let Some(q) = quote {
            if q == b'"' && b == b'\\' {
                idx += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
        } else if matches!(b, b'"' | b'\'') {
            quote = Some(b);
        } else if matches!(b, b'[' | b'{') {
            depth += 1;
        } else if matches!(b, b']' | b'}') {
            depth = depth.saturating_sub(1);
        } else if b == b',' && depth == 0 {
            if let Some(piece) = text.get(start..idx).map(str::trim)
                && !piece.is_empty()
            {
                parts.push(piece);
            }
            start = idx + 1;
        }
        idx += 1;
    }
    if let Some(tail) = text.get(start..).map(str::trim)
        && !tail.is_empty()
    {
        parts.push(tail);
    }
    parts
}

fn key_string_value(clean: &str, wanted_key: &str) -> Option<String> {
    let (key, val) = split_assignment(clean)?;
    (key == wanted_key).then(|| unquote_toml_string(val))?
}

fn split_assignment(clean: &str) -> Option<(&str, &str)> {
    if clean.is_empty() || clean.starts_with('[') {
        return None;
    }
    let (raw_key, raw_val) = clean.split_once('=')?;
    Some((
        raw_key.trim().trim_matches('"').trim_matches('\''),
        raw_val.trim(),
    ))
}

fn reassemble(original: &str, blocks: &[Block<'_>]) -> String {
    let mut out = String::with_capacity(original.len());
    for (idx, block) in blocks.iter().enumerate() {
        if idx == 0
            && block.header.is_none()
            && block.lines.iter().all(|l| matches!(l.kind, Kind::Blank))
        {
            continue;
        }
        for line in &block.lines {
            out.push_str(line.raw);
        }
    }
    if !original.ends_with("\n\n") && out.ends_with("\n\n") {
        while out.ends_with("\n\n") {
            out.pop();
        }
    }
    if !original.ends_with('\n') && out.ends_with('\n') {
        out.pop();
    }
    out
}

//! Text-preserving cutting and string replacement built on the spans from `json.rs`.

use super::json::{Container, Entry, Node, Span, parse, walk};

pub(super) fn cut_at(
    text: &str,
    path: &[&str],
    mut should_cut: impl FnMut(&str, &str) -> bool,
) -> Option<(String, Vec<String>)> {
    let root = parse(text)?;
    let (container, empty_lit) = match walk(&root, path)? {
        Node::Object(c) => (c, "{}"),
        Node::Array(c) => (c, "[]"),
        Node::String(_, _) | Node::Primitive(_) => return None,
    };
    let mut removed = Vec::with_capacity(container.entries.len());
    let mut names = Vec::new();
    for entry in &container.entries {
        let key = entry.key.as_deref().unwrap_or("");
        let span = entry.val.span();
        let cut = should_cut(key, text.get(span.start..span.end)?);
        if cut {
            names.push(key.to_owned());
        }
        removed.push(cut);
    }
    if names.is_empty() {
        return Some((text.to_owned(), Vec::new()));
    }
    if removed.iter().all(|cut| *cut) {
        let mut out = String::with_capacity(text.len());
        out.push_str(text.get(..container.open)?);
        out.push_str(empty_lit);
        out.push_str(text.get(container.close + 1..)?);
        return Some((out, names));
    }
    let spans = deletion_spans(text, container, &removed)?;
    Some((splice_deletions(text, &spans)?, names))
}

pub(super) fn replace_strings(
    text: &str,
    mut mapper: impl FnMut(usize, Option<&str>, &str) -> Option<String>,
) -> Option<(String, Vec<String>)> {
    let root = parse(text)?;
    let (mut edits, mut keys) = (Vec::new(), Vec::new());
    collect_replacements(&root, 0, None, &mut mapper, &mut edits, &mut keys);
    if edits.is_empty() {
        return Some((text.to_owned(), Vec::new()));
    }
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for (span, replacement) in edits {
        out.push_str(text.get(cursor..span.start)?);
        out.push_str(&encode_string(&replacement));
        cursor = span.end;
    }
    out.push_str(text.get(cursor..)?);
    Some((out, keys))
}

fn collect_replacements(
    node: &Node,
    depth: usize,
    key: Option<&str>,
    mapper: &mut impl FnMut(usize, Option<&str>, &str) -> Option<String>,
    edits: &mut Vec<(Span, String)>,
    keys: &mut Vec<String>,
) {
    match node {
        Node::String(span, val) => {
            if let Some(new_val) = mapper(depth, key, val)
                && new_val != *val
            {
                edits.push((*span, new_val));
                let label = key.unwrap_or("value");
                if !keys.iter().any(|k| k == label) {
                    keys.push(label.to_owned());
                }
            }
        }
        Node::Primitive(_) => {}
        Node::Array(c) => {
            for e in &c.entries {
                collect_replacements(&e.val, depth + 1, None, mapper, edits, keys);
            }
        }
        Node::Object(c) => {
            let next = if depth == 0 && key.is_none() {
                0
            } else {
                depth + 1
            };
            for e in &c.entries {
                collect_replacements(&e.val, next, e.key.as_deref(), mapper, edits, keys);
            }
        }
    }
}

fn deletion_spans(text: &str, c: &Container, removed: &[bool]) -> Option<Vec<(usize, usize)>> {
    let bytes = text.as_bytes();
    let last_kept = removed.iter().rposition(|cut| !*cut)?;
    let mut spans = Vec::new();
    if last_kept + 1 < c.entries.len()
        && let Some(comma) = c.entries.get(last_kept).and_then(|e| e.comma)
    {
        let next = c.entries.get(last_kept + 1).map_or(c.close, |e| e.start);
        let between = text.get(comma + 1..next)?;
        let end = if !between.is_empty() && between.bytes().all(is_hws) {
            next
        } else {
            comma + 1
        };
        spans.push((comma, end));
    }
    for (i, entry) in c.entries.iter().enumerate() {
        if removed.get(i) == Some(&true) {
            spans.push(entry_cut_span(bytes, c, entry));
        }
    }
    spans.sort_by_key(|(start, _)| *start);
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
    for (start, end) in spans {
        if let Some(last) = merged.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
        } else {
            merged.push((start, end));
        }
    }
    Some(merged)
}

fn entry_cut_span(bytes: &[u8], c: &Container, entry: &Entry) -> (usize, usize) {
    let (base_start, base_end) = (
        entry.start,
        entry.comma.map_or(entry.val.span().end, |cm| cm + 1),
    );
    let mut indent = base_start;
    while indent > c.open + 1 && bytes.get(indent - 1).copied().is_some_and(is_hws) {
        indent -= 1;
    }
    if indent > c.open && bytes.get(indent - 1) == Some(&b'\n') {
        let tail = advance_inline_tail(bytes, base_end, c.close);
        if bytes.get(tail) == Some(&b'\n') {
            return (indent, tail + 1);
        }
        if bytes.get(tail) == Some(&b'\r') && bytes.get(tail + 1) == Some(&b'\n') {
            return (indent, tail + 2);
        }
        if tail == c.close {
            let nl = indent - 1 - usize::from(indent >= 2 && bytes.get(indent - 2) == Some(&b'\r'));
            return (nl, tail);
        }
    }
    if entry.comma.is_some() {
        let after = advance_hws(bytes, base_end, c.close);
        if after < c.close {
            return (base_start, after);
        }
    }
    (base_start, base_end)
}

fn advance_hws(bytes: &[u8], mut pos: usize, ceiling: usize) -> usize {
    while pos < ceiling && bytes.get(pos).copied().is_some_and(is_hws) {
        pos += 1;
    }
    pos
}

fn advance_inline_tail(bytes: &[u8], mut pos: usize, ceiling: usize) -> usize {
    loop {
        pos = advance_hws(bytes, pos, ceiling);
        if bytes.get(pos) == Some(&b'/') && bytes.get(pos + 1) == Some(&b'/') {
            pos += 2;
            while pos < ceiling && !matches!(bytes.get(pos), Some(b'\n' | b'\r')) {
                pos += 1;
            }
            return pos;
        }
        if bytes.get(pos) == Some(&b'/')
            && bytes.get(pos + 1) == Some(&b'*')
            && let Some(end) = close_inline_block(bytes, pos + 2, ceiling)
        {
            pos = end;
            continue;
        }
        return pos;
    }
}

fn close_inline_block(bytes: &[u8], mut pos: usize, ceiling: usize) -> Option<usize> {
    while pos + 1 < ceiling {
        if matches!(bytes.get(pos), Some(b'\n' | b'\r')) {
            return None;
        }
        if bytes.get(pos) == Some(&b'*') && bytes.get(pos + 1) == Some(&b'/') {
            return Some(pos + 2);
        }
        pos += 1;
    }
    None
}

fn is_hws(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t')
}

fn splice_deletions(text: &str, spans: &[(usize, usize)]) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for &(start, end) in spans {
        out.push_str(text.get(cursor..start)?);
        cursor = end;
    }
    out.push_str(text.get(cursor..)?);
    Some(out)
}

fn encode_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ctrl if (ctrl as u32) < 0x20 => {
                let code = ctrl as u32;
                out.push_str("\\u00");
                out.push(char::from_digit((code >> 4) & 0xf, 16).unwrap_or('0'));
                out.push(char::from_digit(code & 0xf, 16).unwrap_or('0'));
            }
            plain => out.push(plain),
        }
    }
    out.push('"');
    out
}

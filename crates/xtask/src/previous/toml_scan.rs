//! Stateful line-by-line TOML scanner that tracks multi-line strings (`"""` and `'''`), multi-line
//! arrays, quoted header names, and leading comment blocks attached to tables.

#[derive(Clone, Debug)]
pub(super) struct Header {
    pub(super) is_array: bool,
    pub(super) segments: Vec<String>,
}

#[derive(Clone, Debug)]
pub(super) struct Line<'a> {
    pub(super) raw: &'a str,
    pub(super) kind: Kind,
}

#[derive(Clone, Debug)]
pub(super) enum Kind {
    Blank,
    Comment,
    Header(Header),
    /// A top-level statement line, with its comment-stripped first-line text.
    Statement(String),
    /// A line that begins inside an open `"""`, `'''` or `[...]` value.
    Continuation,
}

#[derive(Debug)]
pub(super) struct Block<'a> {
    pub(super) header: Option<Header>,
    pub(super) lines: Vec<Line<'a>>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum MultiQuote {
    Basic,
    Literal,
}

#[derive(Default)]
struct LexState {
    multi: Option<MultiQuote>,
    brackets: usize,
}

pub(super) fn parse_blocks(text: &str) -> Result<Vec<Block<'_>>, &'static str> {
    let lines = scan_lines(text)?;
    if lines.is_empty() {
        return Ok(Vec::new());
    }
    let starts = header_starts(&lines);
    let mut blocks = Vec::new();
    let first_header_start = starts.first().map_or(lines.len(), |(idx, _)| *idx);
    if first_header_start > 0
        && let Some(slice) = lines.get(..first_header_start)
    {
        blocks.push(Block {
            header: None,
            lines: slice.to_vec(),
        });
    }
    for (pos, (start, header)) in starts.iter().enumerate() {
        let end = starts.get(pos + 1).map_or(lines.len(), |(next, _)| *next);
        if let Some(slice) = lines.get(*start..end) {
            blocks.push(Block {
                header: Some(header.clone()),
                lines: slice.to_vec(),
            });
        }
    }
    Ok(blocks)
}

fn header_starts(lines: &[Line<'_>]) -> Vec<(usize, Header)> {
    let mut starts = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let Kind::Header(header) = &line.kind else {
            continue;
        };
        let prev_code = lines
            .get(..idx)
            .unwrap_or_default()
            .iter()
            .rposition(|l| !matches!(l.kind, Kind::Blank | Kind::Comment));
        let window_start = prev_code.map_or(0, |c| c + 1);
        let first_comment = (window_start..idx).find(|&i| {
            lines
                .get(i)
                .is_some_and(|l| matches!(l.kind, Kind::Comment))
        });
        starts.push((first_comment.unwrap_or(idx), header.clone()));
    }
    starts
}

fn scan_lines(text: &str) -> Result<Vec<Line<'_>>, &'static str> {
    let mut state = LexState::default();
    let mut out = Vec::new();
    for raw in text.split_inclusive('\n') {
        let body = raw.trim_end_matches(['\r', '\n']);
        let kind = scan_one_line(body, &mut state)?;
        out.push(Line { raw, kind });
    }
    if state.multi.is_some() {
        return Err("unclosed multi-line string in TOML");
    }
    if state.brackets > 0 {
        return Err("unclosed array in TOML");
    }
    Ok(out)
}

fn scan_one_line(body: &str, state: &mut LexState) -> Result<Kind, &'static str> {
    if state.multi.is_some() || state.brackets > 0 {
        let _ = advance_tokens(body, 0, state)?;
        return Ok(Kind::Continuation);
    }
    let trimmed = body.trim_start_matches([' ', '\t']);
    if trimmed.is_empty() {
        return Ok(Kind::Blank);
    }
    if trimmed.starts_with('#') {
        return Ok(Kind::Comment);
    }
    if trimmed.starts_with('[') {
        let clean_end = advance_tokens(trimmed, 0, state)?;
        if state.multi.is_some() || state.brackets > 0 {
            return Err("malformed TOML table header");
        }
        let header_text = trimmed.get(..clean_end).unwrap_or(trimmed).trim();
        return parse_header(header_text).map(Kind::Header);
    }
    let clean_end = advance_tokens(body, 0, state)?;
    let clean = body.get(..clean_end).unwrap_or(body).trim().to_owned();
    Ok(Kind::Statement(clean))
}

/// Scans TOML tokens on one line, updating `state` and returning the byte index where a top-level
/// `#` comment starts (or `body.len()` when there is none).
fn advance_tokens(body: &str, mut pos: usize, state: &mut LexState) -> Result<usize, &'static str> {
    let bytes = body.as_bytes();
    while let Some(&b) = bytes.get(pos) {
        if let Some(mq) = state.multi {
            pos = advance_in_multiline(bytes, pos, mq, state);
            continue;
        }
        if b == b'#' {
            return Ok(pos);
        }
        if bytes.get(pos..pos + 3) == Some(b"\"\"\"") {
            state.multi = Some(MultiQuote::Basic);
            pos += 3;
        } else if bytes.get(pos..pos + 3) == Some(b"'''") {
            state.multi = Some(MultiQuote::Literal);
            pos += 3;
        } else if b == b'"' {
            pos = skip_single_line_string(bytes, pos + 1, b'"', true)?;
        } else if b == b'\'' {
            pos = skip_single_line_string(bytes, pos + 1, b'\'', false)?;
        } else if b == b'[' {
            state.brackets += 1;
            pos += 1;
        } else if b == b']' {
            state.brackets = state.brackets.saturating_sub(1);
            pos += 1;
        } else {
            pos += 1;
        }
    }
    Ok(bytes.len())
}

fn advance_in_multiline(bytes: &[u8], pos: usize, mq: MultiQuote, state: &mut LexState) -> usize {
    match mq {
        MultiQuote::Basic => {
            if bytes.get(pos) == Some(&b'\\') {
                return (pos + 2).min(bytes.len());
            }
            if bytes.get(pos..pos + 3) == Some(b"\"\"\"") {
                let mut next = pos + 3;
                let mut extra = 0;
                while extra < 2 && bytes.get(next) == Some(&b'"') {
                    next += 1;
                    extra += 1;
                }
                state.multi = None;
                return next;
            }
            pos + 1
        }
        MultiQuote::Literal => {
            if bytes.get(pos..pos + 3) == Some(b"'''") {
                let mut next = pos + 3;
                let mut extra = 0;
                while extra < 2 && bytes.get(next) == Some(&b'\'') {
                    next += 1;
                    extra += 1;
                }
                state.multi = None;
                return next;
            }
            pos + 1
        }
    }
}

fn skip_single_line_string(
    bytes: &[u8],
    mut pos: usize,
    quote: u8,
    escaped: bool,
) -> Result<usize, &'static str> {
    while let Some(&b) = bytes.get(pos) {
        if escaped && b == b'\\' {
            if bytes.get(pos + 1).is_none() {
                return Err("unclosed string in TOML");
            }
            pos += 2;
            continue;
        }
        if b == quote {
            return Ok(pos + 1);
        }
        pos += 1;
    }
    Err("unclosed string in TOML")
}

fn parse_header(trimmed: &str) -> Result<Header, &'static str> {
    let (is_array, inner) = if let Some(rest) = trimmed.strip_prefix("[[") {
        (
            true,
            rest.strip_suffix("]]")
                .ok_or("malformed TOML table header")?,
        )
    } else {
        let body = trimmed
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .ok_or("malformed TOML table header")?;
        (false, body)
    };
    let segments = parse_header_segments(inner)?;
    if segments.is_empty() {
        return Err("empty TOML table header");
    }
    Ok(Header { is_array, segments })
}

fn parse_header_segments(inner: &str) -> Result<Vec<String>, &'static str> {
    let bytes = inner.as_bytes();
    let (mut pos, mut segments) = (0, Vec::new());
    loop {
        while bytes.get(pos).is_some_and(u8::is_ascii_whitespace) {
            pos += 1;
        }
        let Some(&b) = bytes.get(pos) else { break };
        let (segment, next) = if matches!(b, b'"' | b'\'') {
            read_quoted(inner, pos, b)?
        } else {
            read_bare(inner, pos)?
        };
        segments.push(segment);
        pos = next;
        while bytes.get(pos).is_some_and(u8::is_ascii_whitespace) {
            pos += 1;
        }
        match bytes.get(pos) {
            None => break,
            Some(&b'.') => {
                pos += 1;
                if bytes.get(pos).is_none() {
                    return Err("trailing dot in TOML table header");
                }
            }
            Some(_) => return Err("unexpected token in TOML table header"),
        }
    }
    Ok(segments)
}

fn read_quoted(inner: &str, start: usize, quote: u8) -> Result<(String, usize), &'static str> {
    let end = skip_single_line_string(inner.as_bytes(), start + 1, quote, quote == b'"')?;
    let slice = inner
        .get(start..end)
        .ok_or("invalid UTF-8 in TOML header")?;
    let decoded = unquote_toml_string(slice).ok_or("invalid escape in TOML header")?;
    Ok((decoded, end))
}

fn read_bare(inner: &str, start: usize) -> Result<(String, usize), &'static str> {
    let bytes = inner.as_bytes();
    let mut pos = start;
    while bytes
        .get(pos)
        .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        pos += 1;
    }
    if pos == start {
        return Err("invalid bare key in TOML table header");
    }
    Ok((
        inner.get(start..pos).ok_or("invalid UTF-8")?.to_owned(),
        pos,
    ))
}

pub(super) fn unquote_toml_string(raw: &str) -> Option<String> {
    if let Some(inner) = raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        return Some(inner.to_owned());
    }
    let inner = raw.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            }
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

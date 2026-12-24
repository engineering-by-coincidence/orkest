//! Text-preserving scanner for JSON and JSONC files.
//!
//! Settings files hold user comments, trailing commas and custom indentation, so this scanner
//! records exact byte spans of objects, arrays and values in the original text.

pub(super) use super::json_edit::{cut_at, replace_strings};

#[derive(Clone, Copy, Debug)]
pub(super) struct Span {
    pub(super) start: usize,
    pub(super) end: usize,
}

#[derive(Debug)]
pub(super) enum Node {
    String(Span, String),
    Primitive(Span),
    Array(Container),
    Object(Container),
}

#[derive(Debug)]
pub(super) struct Container {
    pub(super) open: usize,
    pub(super) close: usize,
    pub(super) entries: Vec<Entry>,
}

#[derive(Debug)]
pub(super) struct Entry {
    pub(super) key: Option<String>,
    pub(super) start: usize,
    pub(super) val: Node,
    pub(super) comma: Option<usize>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PathState {
    Found,
    Missing,
    Invalid,
}

const MAX_DEPTH: usize = 64;

impl Node {
    pub(super) fn span(&self) -> Span {
        match self {
            Self::String(span, _) | Self::Primitive(span) => *span,
            Self::Array(c) | Self::Object(c) => Span {
                start: c.open,
                end: c.close + 1,
            },
        }
    }
}

pub(super) fn is_valid_object(text: &str) -> bool {
    matches!(parse(text), Some(Node::Object(_)))
}

pub(super) fn check_container(text: &str, path: &[&str], want_object: bool) -> PathState {
    let Some(root) = parse(text) else {
        return PathState::Invalid;
    };
    if !matches!(root, Node::Object(_)) && !path.is_empty() {
        return PathState::Invalid;
    }
    let mut current = &root;
    for segment in path {
        let Node::Object(c) = current else {
            return PathState::Invalid;
        };
        let Some(entry) = c
            .entries
            .iter()
            .find(|e| e.key.as_deref() == Some(*segment))
        else {
            return PathState::Missing;
        };
        current = &entry.val;
    }
    match (want_object, current) {
        (true, Node::Object(_)) | (false, Node::Array(_)) => PathState::Found,
        _ => PathState::Invalid,
    }
}

pub(super) fn decode_string(raw: &str) -> Option<String> {
    match parse(raw)? {
        Node::String(_, value) => Some(value),
        _ => None,
    }
}

pub(super) fn string_at(text: &str, path: &[&str]) -> Option<String> {
    let root = parse(text)?;
    match walk(&root, path)? {
        Node::String(_, value) => Some(value.clone()),
        _ => None,
    }
}

pub(super) fn u32_at(text: &str, path: &[&str]) -> Option<u32> {
    let root = parse(text)?;
    match walk(&root, path)? {
        Node::Primitive(span) => text.get(span.start..span.end)?.parse::<u32>().ok(),
        Node::String(_, value) => value.parse::<u32>().ok(),
        Node::Array(_) | Node::Object(_) => None,
    }
}

pub(super) fn string_array_at(text: &str, path: &[&str]) -> Option<Vec<String>> {
    let root = parse(text)?;
    let Node::Array(c) = walk(&root, path)? else {
        return None;
    };
    c.entries
        .iter()
        .map(|e| match &e.val {
            Node::String(_, value) => Some(value.clone()),
            _ => None,
        })
        .collect()
}

pub(super) fn object_members_at<'a>(
    text: &'a str,
    path: &[&str],
) -> Option<Vec<(String, &'a str)>> {
    let root = parse(text)?;
    let Node::Object(c) = walk(&root, path)? else {
        return None;
    };
    c.entries
        .iter()
        .map(|e| {
            Some((
                e.key.clone()?,
                text.get(e.val.span().start..e.val.span().end)?,
            ))
        })
        .collect()
}

pub(super) fn any_string(
    text: &str,
    mut predicate: impl FnMut(usize, Option<&str>, &str) -> bool,
) -> Option<bool> {
    Some(find_string(&parse(text)?, 0, None, &mut predicate))
}

fn find_string(
    node: &Node,
    depth: usize,
    key: Option<&str>,
    pred: &mut impl FnMut(usize, Option<&str>, &str) -> bool,
) -> bool {
    match node {
        Node::String(_, val) => pred(depth, key, val),
        Node::Primitive(_) => false,
        Node::Array(c) => c
            .entries
            .iter()
            .any(|e| find_string(&e.val, depth + 1, None, pred)),
        Node::Object(c) => {
            let next = depth + usize::from(key.is_some());
            c.entries
                .iter()
                .any(|e| find_string(&e.val, next, e.key.as_deref(), pred))
        }
    }
}

pub(super) fn walk<'a>(mut current: &'a Node, path: &[&str]) -> Option<&'a Node> {
    for segment in path {
        let Node::Object(c) = current else {
            return None;
        };
        current = &c
            .entries
            .iter()
            .find(|e| e.key.as_deref() == Some(*segment))?
            .val;
    }
    Some(current)
}

pub(super) fn parse(text: &str) -> Option<Node> {
    let mut sc = Scanner {
        text,
        bytes: text.as_bytes(),
        pos: 0,
    };
    sc.skip_space()?;
    let root = sc.value(0)?;
    sc.skip_space()?;
    (sc.pos == sc.bytes.len()).then_some(root)
}

struct Scanner<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl Scanner<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_space(&mut self) -> Option<()> {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else if b == b'/' && self.bytes.get(self.pos + 1) == Some(&b'/') {
                self.skip_line_comment();
            } else if b == b'/' && self.bytes.get(self.pos + 1) == Some(&b'*') {
                self.pos += 2;
                self.skip_block()?;
            } else {
                break;
            }
        }
        Some(())
    }

    fn skip_line_comment(&mut self) {
        self.pos += 2;
        while let Some(ch) = self.peek() {
            self.pos += 1;
            if ch == b'\n' {
                break;
            }
        }
    }

    fn skip_block(&mut self) -> Option<()> {
        while self.pos + 1 < self.bytes.len() {
            if self.bytes.get(self.pos) == Some(&b'*')
                && self.bytes.get(self.pos + 1) == Some(&b'/')
            {
                self.pos += 2;
                return Some(());
            }
            self.pos += 1;
        }
        None
    }

    fn value(&mut self, depth: usize) -> Option<Node> {
        if depth > MAX_DEPTH {
            return None;
        }
        match self.peek()? {
            b'"' => self.string().map(|(s, v)| Node::String(s, v)),
            b'{' => self.container(depth + 1, true).map(Node::Object),
            b'[' => self.container(depth + 1, false).map(Node::Array),
            b'-' | b'0'..=b'9' => self.number().map(Node::Primitive),
            b't' => self.keyword(b"true").map(Node::Primitive),
            b'f' => self.keyword(b"false").map(Node::Primitive),
            b'n' => self.keyword(b"null").map(Node::Primitive),
            _ => None,
        }
    }

    fn container(&mut self, depth: usize, is_obj: bool) -> Option<Container> {
        let (open, closer) = (self.pos, if is_obj { b'}' } else { b']' });
        self.pos += 1;
        let mut entries = Vec::new();
        loop {
            self.skip_space()?;
            if self.peek()? == closer {
                let close = self.pos;
                self.pos += 1;
                return Some(Container {
                    open,
                    close,
                    entries,
                });
            }
            let mut entry = self.entry(depth, is_obj)?;
            self.skip_space()?;
            match self.peek()? {
                b',' => {
                    entry.comma = Some(self.pos);
                    self.pos += 1;
                    entries.push(entry);
                }
                ch if ch == closer => {
                    let close = self.pos;
                    self.pos += 1;
                    entries.push(entry);
                    return Some(Container {
                        open,
                        close,
                        entries,
                    });
                }
                _ => return None,
            }
        }
    }

    fn entry(&mut self, depth: usize, is_obj: bool) -> Option<Entry> {
        if !is_obj {
            let start = self.pos;
            return Some(Entry {
                key: None,
                start,
                val: self.value(depth)?,
                comma: None,
            });
        }
        let (kspan, key) = self.string()?;
        self.skip_space()?;
        if self.peek()? != b':' {
            return None;
        }
        self.pos += 1;
        self.skip_space()?;
        Some(Entry {
            key: Some(key),
            start: kspan.start,
            val: self.value(depth)?,
            comma: None,
        })
    }

    fn string(&mut self) -> Option<(Span, String)> {
        if self.peek()? != b'"' {
            return None;
        }
        let start = self.pos;
        self.pos += 1;
        let mut out = String::new();
        while let Some(b) = self.peek() {
            if b == b'"' {
                self.pos += 1;
                return Some((
                    Span {
                        start,
                        end: self.pos,
                    },
                    out,
                ));
            }
            if b < 0x20 {
                return None;
            }
            if b == b'\\' {
                self.pos += 1;
                out.push(self.escape()?);
            } else {
                let ch = self.text.get(self.pos..)?.chars().next()?;
                self.pos += ch.len_utf8();
                out.push(ch);
            }
        }
        None
    }

    fn escape(&mut self) -> Option<char> {
        let b = self.peek()?;
        self.pos += 1;
        match b {
            b'"' => Some('"'),
            b'\\' => Some('\\'),
            b'/' => Some('/'),
            b'b' => Some('\x08'),
            b'f' => Some('\x0c'),
            b'n' => Some('\n'),
            b'r' => Some('\r'),
            b't' => Some('\t'),
            b'u' => self.unicode_escape(),
            _ => None,
        }
    }

    fn unicode_escape(&mut self) -> Option<char> {
        let hi = self.hex4()?;
        if (0xD800..=0xDBFF).contains(&hi) {
            if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                return None;
            }
            self.pos += 2;
            let lo = self.hex4()?;
            if !(0xDC00..=0xDFFF).contains(&lo) {
                return None;
            }
            let cp = 0x1_0000 + (((u32::from(hi) - 0xD800) << 10) | (u32::from(lo) - 0xDC00));
            return char::from_u32(cp);
        }
        char::from_u32(u32::from(hi))
    }

    fn hex4(&mut self) -> Option<u16> {
        let chunk = self.text.get(self.pos..self.pos + 4)?;
        if !chunk.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        self.pos += 4;
        u16::from_str_radix(chunk, 16).ok()
    }

    fn keyword(&mut self, expected: &[u8]) -> Option<Span> {
        let (start, end) = (self.pos, self.pos + expected.len());
        if self.bytes.get(start..end) != Some(expected) {
            return None;
        }
        if self
            .bytes
            .get(end)
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
        {
            return None;
        }
        self.pos = end;
        Some(Span { start, end })
    }

    fn number(&mut self) -> Option<Span> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek()? {
            b'0' => {
                self.pos += 1;
                if self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    return None;
                }
            }
            b'1'..=b'9' => self.digits()?,
            _ => return None,
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            self.digits()?;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            self.digits()?;
        }
        if self
            .peek()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        {
            return None;
        }
        Some(Span {
            start,
            end: self.pos,
        })
    }

    fn digits(&mut self) -> Option<()> {
        if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
            return None;
        }
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.pos += 1;
        }
        Some(())
    }
}

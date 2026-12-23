//! JSON text, taken apart one level at a time and put together again.
//!
//! An edit made this way leaves the rest of a file as its owner wrote it, down to the order of the
//! keys and the spelling of the values.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Result;
use serde_json::ser::{PrettyFormatter, Serializer};
use serde_json::value::RawValue;

/// The members of an object in their order, each value as text.
pub(crate) struct Members(Vec<(String, String)>);

impl Members {
    pub(crate) fn of(text: &str) -> Result<Self> {
        let values: BTreeMap<String, &RawValue> = serde_json::from_str(text)?;
        let mut members: Vec<_> = values.into_iter().collect();
        // Each value is a part of the text, so its address says where it stood.
        members.sort_by_key(|(_, value)| value.get().as_ptr());
        let owned = |(name, value): (String, &RawValue)| (name, value.get().to_owned());
        Ok(Self(members.into_iter().map(owned).collect()))
    }

    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        let member = self.0.iter().find(|(other, _)| other == name);
        member.map(|(_, value)| value.as_str())
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(name, _)| name.as_str())
    }

    /// Sets a value where the old one was, or at the end when there was none.
    pub(crate) fn set(&mut self, name: &str, value: String) {
        match self.0.iter_mut().find(|(other, _)| other == name) {
            Some((_, old)) => *old = value,
            None => self.0.push((name.to_owned(), value)),
        }
    }

    pub(crate) fn retain(&mut self, keep: impl Fn(&str, &str) -> bool) {
        self.0.retain(|(name, value)| keep(name, value));
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The items of an array, each as text.
pub(crate) fn items(text: &str) -> Result<Vec<String>> {
    let items: Vec<&RawValue> = serde_json::from_str(text)?;
    Ok(items
        .into_iter()
        .map(|item| item.get().to_owned())
        .collect())
}

/// How a file is indented. Text is written the same way, at a given depth in the file.
pub(crate) struct Layout<'a> {
    indent: &'a str,
}

impl<'a> Layout<'a> {
    pub(crate) fn of(text: &'a str) -> Self {
        let indent = text
            .lines()
            .filter_map(|line| line.strip_suffix(line.trim_start()))
            .find(|indent| !indent.is_empty())
            .unwrap_or("  ");
        Self { indent }
    }

    pub(crate) fn object(&self, depth: usize, members: &Members) -> Result<String> {
        let member = |(name, value): &(String, String)| {
            Ok(format!("{}: {value}", serde_json::to_string(name)?))
        };
        let members: Result<Vec<_>> = members.0.iter().map(member).collect();
        Ok(self.block(depth, ['{', '}'], &members?))
    }

    pub(crate) fn array(&self, depth: usize, items: &[String]) -> String {
        self.block(depth, ['[', ']'], items)
    }

    pub(crate) fn value(&self, depth: usize, value: &impl Serialize) -> Result<String> {
        let mut text = Vec::new();
        let formatter = PrettyFormatter::with_indent(self.indent.as_bytes());
        value.serialize(&mut Serializer::with_formatter(&mut text, formatter))?;
        let line_break = format!("\n{}", self.indent.repeat(depth));
        Ok(String::from_utf8_lossy(&text).replace('\n', &line_break))
    }

    fn block(&self, depth: usize, [open, close]: [char; 2], lines: &[String]) -> String {
        if lines.is_empty() {
            return format!("{open}{close}");
        }
        let outside = self.indent.repeat(depth);
        let inside = self.indent.repeat(depth + 1);
        let lines = lines.join(&format!(",\n{inside}"));
        format!("{open}\n{inside}{lines}\n{outside}{close}")
    }
}

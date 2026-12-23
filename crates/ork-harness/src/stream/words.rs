//! The words in what a CLI prints, for those who follow a worker.

use serde_json::Value;

/// The most letters of a call or a refusal that are of use to someone who follows a worker.
const LONGEST: usize = 200;

/// A field that is a text. Without one it is empty.
pub(crate) fn text<'a>(value: &'a Value, field: &str) -> &'a str {
    let value = value.get(field).and_then(Value::as_str);
    value.unwrap_or_default()
}

pub(crate) fn is_true(value: &Value, field: &str) -> bool {
    value.get(field).and_then(Value::as_bool) == Some(true)
}

/// The use of a tool, as one line. Kiro takes the name from one of the parameters, so what says the
/// same as the name is left out.
pub(crate) fn call(tool: &str, parameters: Option<&Value>) -> String {
    let mut parameters = texts(parameters);
    parameters.retain(|it| *it != tool);
    format!("{tool} {}", join(&parameters))
        .trim_end()
        .to_owned()
}

/// All texts inside a value, as one line that is not too long.
pub(crate) fn line(value: Option<&Value>) -> String {
    join(&texts(value))
}

fn texts(value: Option<&Value>) -> Vec<&str> {
    match value {
        Some(Value::String(text)) => vec![text],
        Some(Value::Array(items)) => items.iter().flat_map(|item| texts(Some(item))).collect(),
        Some(Value::Object(fields)) => fields
            .iter()
            .filter(|(name, _)| *name != "type")
            .flat_map(|(_, field)| texts(Some(field)))
            .collect(),
        _ => Vec::new(),
    }
}

fn join(texts: &[&str]) -> String {
    let words: Vec<&str> = texts.iter().flat_map(|it| it.split_whitespace()).collect();
    let line = words.join(" ");
    let mut letters = line.chars();
    let start: String = letters.by_ref().take(LONGEST).collect();
    if letters.next().is_none() {
        start
    } else {
        start + "..."
    }
}

/// Codex passes on what its vendor answers, which can be JSON.
pub(crate) fn reason(text: &str) -> String {
    let answer: Option<Value> = serde_json::from_str(text).ok();
    let reason = answer.as_ref().and_then(|it| it.pointer("/error/message"));
    reason.and_then(Value::as_str).unwrap_or(text).to_owned()
}

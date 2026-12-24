//! What `cargo xtask install` did, and how it says so.

#[derive(Default)]
pub(crate) struct Log {
    pub(crate) lines: Vec<String>,
    pub(crate) problems: Vec<String>,
}

impl Log {
    pub(crate) fn action(&mut self, verb: &str, detail: &str) {
        self.lines.push(format!("{verb:<8} {detail}"));
    }

    pub(crate) fn problem(&mut self, message: &str) {
        if !self.problems.iter().any(|existing| existing == message) {
            self.problems.push(message.to_owned());
        }
    }
}

#[derive(Debug)]
pub(crate) struct Report {
    pub(crate) ok: bool,
    pub(crate) lines: Vec<String>,
    pub(crate) problems: Vec<String>,
    pub(crate) incomplete_note: Option<String>,
    pub(crate) is_check: bool,
}

impl Report {
    pub(crate) fn fatal(message: impl Into<String>, is_check: bool) -> Self {
        Self {
            ok: false,
            lines: Vec::new(),
            problems: vec![message.into()],
            incomplete_note: None,
            is_check,
        }
    }

    pub(crate) fn render(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.is_check && (self.ok || !self.lines.is_empty()) {
            out.push("Nothing was changed (--check).".to_owned());
        }
        out.extend(self.lines.iter().cloned());
        out.extend(self.problems.iter().map(|p| format!("error: {p}")));
        if let Some(note) = &self.incomplete_note {
            if !out.is_empty() {
                out.push(String::new());
            }
            out.push(note.clone());
        }
        out
    }
}

pub(crate) fn format_incomplete_note(items: &[&str], desktop: bool) -> String {
    let pending = match items {
        [] => String::new(),
        [only] => (*only).to_owned(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    };
    let retry_cmd = if desktop {
        "cargo xtask install --desktop"
    } else {
        "cargo xtask install"
    };
    format!("Not done yet: {pending}. Fix what failed above and run {retry_cmd} again.")
}

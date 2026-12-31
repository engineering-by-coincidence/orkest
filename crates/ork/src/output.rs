//! The only module that writes to the terminal, with the one below it for whole pages.

mod terminal;

use std::fmt::Display;
use std::fs::File;
use std::io::{self, IsTerminal, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::MetadataExt;

use ork_gate::Streams;
use ork_harness::Answer;
use serde::Serialize;

pub(crate) use self::terminal::Terminal;
use crate::error::Error;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Format {
    Text,
    Json,
}

impl Format {
    pub(crate) fn from_json_flag(json: bool) -> Self {
        if json { Self::Json } else { Self::Text }
    }
}

/// Writes one report to standard output in the requested format.
#[expect(
    clippy::disallowed_methods,
    reason = "this module is where reports reach the terminal"
)]
pub(crate) fn emit<Report: Serialize + Display>(
    report: &Report,
    format: Format,
) -> Result<(), Error> {
    match format {
        Format::Text => {
            let mut out = io::stdout().lock();
            writeln!(out, "{}", plain(report))?;
            out.flush()?;
        }
        Format::Json => json(report)?,
    }
    Ok(())
}

/// Writes a hook's answer to standard output as plain text or JSON.
#[expect(
    clippy::disallowed_methods,
    reason = "this module is where answers reach the harness"
)]
pub(crate) fn answer(answer: &Answer) -> Result<(), Error> {
    match answer {
        Answer::Text(text) => {
            let mut out = io::stdout().lock();
            writeln!(out, "{}", plain(text))?;
            out.flush()?;
            Ok(())
        }
        Answer::Json(value) => json(value),
    }
}

/// Writes one value to standard output as JSON.
#[expect(
    clippy::disallowed_methods,
    reason = "this module is where reports reach the terminal"
)]
pub(crate) fn json(value: &impl Serialize) -> Result<(), Error> {
    // If this fails, half of it would be worse than nothing.
    let text = serde_json::to_string_pretty(value)?;
    let mut out = io::stdout().lock();
    writeln!(out, "{text}")?;
    out.flush()?;
    Ok(())
}

/// Writes one value to standard output as JSON on a line of its own, for a program that waits for it.
#[expect(
    clippy::disallowed_methods,
    reason = "this module is where answers reach the program that asked"
)]
pub(crate) fn line(value: &impl Serialize) -> Result<(), Error> {
    let line = serde_json::to_string(value)?;
    let mut out = io::stdout().lock();
    writeln!(out, "{line}")?;
    out.flush()?;
    Ok(())
}

/// The terminal, for the output of a command that ork runs.
#[expect(
    clippy::disallowed_methods,
    reason = "this module is where a command's output reaches the terminal"
)]
pub(crate) fn streams() -> Streams {
    let (stdout, stderr) = (io::stdout(), io::stderr());
    let is_one = place(&stdout).is_some_and(|it| place(&stderr) == Some(it));
    Streams {
        stdout: Box::new(stdout),
        stderr: if is_one { None } else { Some(Box::new(stderr)) },
    }
}

/// The device and the number of the file, pipe or terminal that a stream leads to.
fn place(stream: &impl AsFd) -> Option<(u64, u64)> {
    let file = File::from(stream.as_fd().try_clone_to_owned().ok()?);
    let file = file.metadata().ok()?;
    Some((file.dev(), file.ino()))
}

/// In front of every line of an entry in the log of a worker but the first.
const INDENT: &str = "      ";

/// Formats and streams the log of a worker to standard output.
pub(crate) struct Follower {
    is_terminal: bool,
    thoughts: Thoughts,
}

/// Tells the thoughts in the log of a worker from the rest. One can go on over several lines.
#[derive(Default)]
pub(crate) struct Thoughts {
    in_thought: bool,
}

impl Follower {
    #[expect(
        clippy::disallowed_methods,
        reason = "this module is where terminal capabilities are inspected"
    )]
    pub(crate) fn new() -> Self {
        Self {
            is_terminal: io::stdout().is_terminal(),
            thoughts: Thoughts::default(),
        }
    }

    /// Passes on newly read log lines, dimming thoughts when writing to a terminal.
    #[expect(
        clippy::disallowed_methods,
        reason = "this module is where texts reach the terminal"
    )]
    pub(crate) fn passage(&mut self, text: &str) -> io::Result<()> {
        let rendered = self.render(text);
        let mut stdout = io::stdout().lock();
        stdout.write_all(rendered.as_bytes())?;
        stdout.flush()
    }

    fn render(&mut self, text: &str) -> String {
        let cleaned = plain(text);
        if !self.is_terminal {
            return cleaned;
        }
        let mut out = String::with_capacity(cleaned.len());
        for piece in cleaned.split_inclusive('\n') {
            let (line, ending) = match piece.strip_suffix('\n') {
                Some(line) => (line, "\n"),
                None => (piece, ""),
            };
            let (text, thought) = self.thoughts.split(line);
            out.push_str(text);
            if let Some(thought) = thought {
                out.push_str("\x1b[2m");
                out.push_str(thought);
                out.push_str("\x1b[0m");
            }
            out.push_str(ending);
        }
        out
    }
}

impl Thoughts {
    /// The start of a line, and what is a thought after that.
    pub(crate) fn split<'a>(&mut self, line: &'a str) -> (&'a str, Option<&'a str>) {
        if line.is_empty() {
            return (line, None);
        }
        if line.starts_with(INDENT) {
            let parts = line.split_at_checked(INDENT.len());
            let parts = parts.filter(|_| self.in_thought);
            return parts.map_or((line, None), |(start, rest)| (start, Some(rest)));
        }
        let thought = split_timestamp(line)
            .and_then(|(time, text)| Some((time, text.strip_prefix("thinking: ")?)));
        self.in_thought = thought.is_some();
        thought.map_or((line, None), |(time, thought)| (time, Some(thought)))
    }
}

fn split_timestamp(line: &str) -> Option<(&str, &str)> {
    let colon = line.find(':')?;
    let space = colon.checked_add(3)?;
    (line.get(space..space + 1) == Some(" ")).then(|| line.split_at(space + 1))
}

/// Writes one line about progress to standard error, apart from the output it is about.
#[expect(
    clippy::disallowed_methods,
    reason = "this module is where notes reach the terminal"
)]
pub(crate) fn note(text: &str) {
    let _ = writeln!(io::stderr().lock(), "{}", plain(text));
}

/// Writes a failure to standard error. If that fails too there is nowhere left to report it.
#[expect(
    clippy::disallowed_methods,
    reason = "this module is where failures reach the terminal"
)]
pub(crate) fn failure(error: &Error) {
    let _ = writeln!(io::stderr().lock(), "error: {}", plain(error));
}

/// The text without the characters that command a terminal. A name or an answer can hold some.
fn plain(text: impl Display) -> String {
    let mut text = text.to_string();
    text.retain(|letter| !letter.is_control() || matches!(letter, '\n' | '\t'));
    text
}

#[cfg(test)]
mod tests {
    use super::{Follower, Thoughts};

    #[test]
    fn thoughts_are_prefixed_for_pipes_and_dimmed_for_terminals() {
        let log = " 0:05 thinking: First\x1b[31m line.\n\n      Second line.\n 0:06 Answer.\n";
        let mut piped = Follower {
            is_terminal: false,
            thoughts: Thoughts::default(),
        };
        assert_eq!(
            piped.render(log),
            " 0:05 thinking: First[31m line.\n\n      Second line.\n 0:06 Answer.\n"
        );

        let mut tty = Follower {
            is_terminal: true,
            thoughts: Thoughts::default(),
        };
        assert_eq!(
            tty.render(log),
            " 0:05 \x1b[2mFirst[31m line.\x1b[0m\n\n      \x1b[2mSecond line.\x1b[0m\n 0:06 Answer.\n"
        );
    }
}

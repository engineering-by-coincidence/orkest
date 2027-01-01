//! Reads a shell command line far enough to tell which commands it runs.
//!
//! This is not a shell. It understands quotes, substitutions, redirections, comments and here
//! documents, so that text which only mentions a command is not mistaken for one.

use std::iter::Peekable;
use std::mem;
use std::str::CharIndices;

/// Deeper nesting than this is not something a person or an agent writes.
const MAX_DEPTH: usize = 16;

/// A simple command: its words, and the text they were read from.
pub(crate) struct Command {
    pub(crate) words: Vec<String>,
    /// Where each subshell around it starts in the line, the outermost first.
    pub(crate) shell: Vec<usize>,
    source: String,
    /// Where each word starts in the source.
    starts: Vec<usize>,
}

impl Command {
    /// The command as it was written, quotes and all, without the given number of words in front.
    pub(crate) fn source_after(&self, words: usize) -> &str {
        let start = self.starts.get(words).copied().unwrap_or_default();
        self.source.get(start..).unwrap_or_default()
    }
}

/// Every simple command in the line, including those inside substitutions.
/// Nothing when the line cannot be read, for example because a quote is never closed.
pub(crate) fn commands(line: &str) -> Vec<Command> {
    let mut reader = Reader {
        line,
        rest: line.char_indices().peekable(),
        found: Vec::new(),
        heredocs: Vec::new(),
        depth: 0,
        shell: Vec::new(),
    };
    reader.list(false).map_or_else(Vec::new, |()| reader.found)
}

struct Reader<'line> {
    line: &'line str,
    rest: Peekable<CharIndices<'line>>,
    found: Vec<Command>,
    /// Here documents whose text starts on the next line.
    heredocs: Vec<Heredoc>,
    depth: usize,
    /// The subshells around the next letter.
    shell: Vec<usize>,
}

struct Heredoc {
    delimiter: String,
    indented: bool,
}

impl Heredoc {
    fn ends_at(&self, line: &str) -> bool {
        let indentation: &[char] = if self.indented { &['\t'] } else { &[] };
        line.trim_start_matches(indentation) == self.delimiter
    }
}

/// The simple command being read.
#[derive(Default)]
struct Simple {
    words: Vec<Word>,
    word: Option<Word>,
    next: Next,
}

struct Word {
    text: String,
    start: usize,
    end: usize,
}

/// What the next word is.
#[derive(Default)]
enum Next {
    #[default]
    Argument,
    RedirectionTarget,
    Delimiter {
        indented: bool,
    },
}

impl Word {
    fn at(start: usize) -> Self {
        Self {
            text: String::new(),
            start,
            end: start,
        }
    }
}

impl Reader<'_> {
    /// Reads commands up to the end of the line, or up to the closing parenthesis when nested.
    fn list(&mut self, nested: bool) -> Option<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return None;
        }
        if nested {
            let start = self.position();
            self.shell.push(start);
        }
        let mut simple = Simple::default();
        let mut closed = !nested;
        while let Some((start, letter)) = self.rest.next() {
            match letter {
                ')' if nested => {
                    closed = true;
                    break;
                }
                ' ' | '\t' | '\r' => self.end_word(&mut simple),
                '<' | '>' => self.redirection(&mut simple, letter),
                '&' if self.take(|letter| letter == '>') => self.redirection(&mut simple, '>'),
                ';' | '|' | '&' | ')' => self.end_command(&mut simple),
                '(' => {
                    self.end_command(&mut simple);
                    self.list(true)?;
                }
                '\n' => {
                    self.end_command(&mut simple);
                    self.skip_heredocs();
                }
                '#' if simple.word.is_none() => self.skip_comment(),
                // A line that goes on. It does not start a word.
                '\\' if self.take(|letter| letter == '\n') => {}
                _ => {
                    let word = simple.word.get_or_insert_with(|| Word::at(start));
                    self.part(letter, &mut word.text)?;
                    word.end = self.position();
                }
            }
        }
        self.end_command(&mut simple);
        if nested {
            self.shell.pop();
        }
        self.depth -= 1;
        closed.then_some(())
    }

    /// Reads one piece of a word: a plain character, a quoted string or a substitution.
    fn part(&mut self, letter: char, word: &mut String) -> Option<()> {
        match letter {
            '\\' => word.extend(self.letter()),
            '\'' => loop {
                match self.letter()? {
                    '\'' => break,
                    quoted => word.push(quoted),
                }
            },
            '"' => self.double_quoted(word)?,
            '$' => self.dollar(word)?,
            '`' => self.backquoted(word)?,
            plain => word.push(plain),
        }
        Some(())
    }

    fn double_quoted(&mut self, word: &mut String) -> Option<()> {
        loop {
            match self.letter()? {
                '"' => return Some(()),
                '$' => self.dollar(word)?,
                '`' => self.backquoted(word)?,
                '\\' => match self.letter()? {
                    '\n' => {}
                    escaped => word.push(escaped),
                },
                quoted => word.push(quoted),
            }
        }
    }

    /// A substituted command runs too. In the word it leaves a placeholder.
    fn dollar(&mut self, word: &mut String) -> Option<()> {
        word.push('$');
        if self.take(|letter| letter == '(') {
            word.push_str("()");
            return self.list(true);
        }
        if self.take(|letter| letter == '{') {
            while self.letter()? != '}' {}
            word.push_str("{}");
        }
        Some(())
    }

    fn backquoted(&mut self, word: &mut String) -> Option<()> {
        let mut inner = String::new();
        loop {
            match self.letter()? {
                '`' => break,
                '\\' => inner.push(self.letter()?),
                letter => inner.push(letter),
            }
        }
        let end = self.position();
        let outer = [&*self.shell, &[end]].concat();
        self.found
            .extend(commands(&inner).into_iter().map(|mut it| {
                it.shell.splice(0..0, outer.iter().copied());
                it
            }));
        word.push_str("$()");
        Some(())
    }

    fn redirection(&mut self, simple: &mut Simple, first: char) {
        let is_descriptor = |word: &Word| word.text.chars().all(|digit| digit.is_ascii_digit());
        if simple.word.as_ref().is_some_and(is_descriptor) {
            simple.word = None;
        }
        self.end_word(simple);
        if first == '<' && self.take(|letter| letter == '<') {
            simple.next = if self.take(|letter| letter == '<') {
                Next::RedirectionTarget
            } else {
                let indented = self.take(|letter| letter == '-');
                Next::Delimiter { indented }
            };
            return;
        }
        while self.take(|letter| matches!(letter, '>' | '&' | '|')) {}
        // "<(" and ">(" start a command whose output or input stands in for a file.
        if self.rest.peek().is_none_or(|(_, letter)| *letter != '(') {
            simple.next = Next::RedirectionTarget;
        }
    }

    fn end_word(&mut self, simple: &mut Simple) {
        let Some(word) = simple.word.take() else {
            return;
        };
        match mem::take(&mut simple.next) {
            Next::Argument => simple.words.push(word),
            Next::RedirectionTarget => {}
            Next::Delimiter { indented } => self.heredocs.push(Heredoc {
                delimiter: word.text,
                indented,
            }),
        }
    }

    fn end_command(&mut self, simple: &mut Simple) {
        self.end_word(simple);
        let words = mem::take(simple).words;
        let (Some(first), Some(last)) = (words.first(), words.last()) else {
            return;
        };
        let source = self.line.get(first.start..last.end).unwrap_or_default();
        self.found.push(Command {
            source: source.to_owned(),
            starts: words.iter().map(|word| word.start - first.start).collect(),
            words: words.into_iter().map(|word| word.text).collect(),
            shell: self.shell.clone(),
        });
    }

    fn skip_comment(&mut self) {
        while self.take(|letter| letter != '\n') {}
    }

    fn skip_heredocs(&mut self) {
        for heredoc in mem::take(&mut self.heredocs) {
            while self.line().is_some_and(|line| !heredoc.ends_at(&line)) {}
        }
    }

    fn line(&mut self) -> Option<String> {
        self.rest.peek()?;
        let mut line = String::new();
        while let Some(letter) = self.letter().filter(|letter| *letter != '\n') {
            line.push(letter);
        }
        Some(line)
    }

    fn letter(&mut self) -> Option<char> {
        self.rest.next().map(|(_, letter)| letter)
    }

    /// Moves past the next letter if it is a wanted one.
    fn take(&mut self, wanted: impl Fn(char) -> bool) -> bool {
        self.rest.next_if(|(_, letter)| wanted(*letter)).is_some()
    }

    fn position(&mut self) -> usize {
        self.rest
            .peek()
            .map_or(self.line.len(), |(position, _)| *position)
    }
}

#[cfg(test)]
mod tests {
    use super::commands;

    /// Each command as its words joined with a bar, so that a word with a space stands out.
    fn read(line: &str) -> Vec<String> {
        commands(line)
            .iter()
            .map(|command| command.words.join("|"))
            .collect()
    }

    #[test]
    fn a_command_is_quoted_as_it_was_written() {
        let line = r#"é; A=1 b "${c}" 'd e' $(f) 2>&1 | g"#;
        let sources: Vec<String> = commands(line)
            .iter()
            .map(|command| command.source_after(1).into())
            .collect();
        assert_eq!(sources, ["é", "f", r#"b "${c}" 'd e' $(f)"#, "g"]);
    }

    #[test]
    fn operators_separate_commands() {
        assert_eq!(
            read("a 1 && b; c | d & e\nf"),
            ["a|1", "b", "c", "d", "e", "f"]
        );
        assert_eq!(read("(a; b) && { c; }"), ["a", "b", "{|c", "}"]);
    }

    #[test]
    fn quotes_and_escapes_make_one_word() {
        assert_eq!(
            read(r#"a 'b; c' "d && e" f\ g '' "h\"i""#),
            [r#"a|b; c|d && e|f g||h"i"#]
        );
        assert_eq!(read("a \\\n b"), ["a|b"]);
    }

    #[test]
    fn redirections_are_not_arguments() {
        assert_eq!(read("a 1 > out 2>&1 < in &> all >> more"), ["a|1"]);
        assert_eq!(read("a <<< 'text' b"), ["a|b"]);
        assert_eq!(read("a <(b c) d"), ["a", "b|c", "d"]);
    }

    #[test]
    fn here_documents_and_comments_are_skipped() {
        assert_eq!(read("a <<'END' | b\nc\nEND\nd"), ["a", "b", "d"]);
        assert_eq!(read("a <<-END\n\tc\n\tEND\nd"), ["a", "d"]);
        assert_eq!(read("a # b\nc#d"), ["a", "c#d"]);
    }

    #[test]
    fn substitutions_run_commands_of_their_own() {
        assert_eq!(
            read(r#"a "$(b "c d")" `e` ${f:-g}"#),
            ["b|c d", "e", "a|$()|$()|${}"]
        );
        let message = "a -m \"$(cat <<'END'\nsay \"b\nc\nEND\n)\" && d";
        assert_eq!(read(message), ["cat", "a|-m|$()", "d"]);
    }

    #[test]
    fn what_cannot_be_read_yields_nothing() {
        assert_eq!(read("a && b 'c"), Vec::<String>::new());
        assert_eq!(read("a && \"$(b"), Vec::<String>::new());
        assert_eq!(read(&"(".repeat(100_000)), Vec::<String>::new());
    }
}

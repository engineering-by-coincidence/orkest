//! Which calls only look whether something has changed.
//!
//! A worker that waits makes them again and again. An event holds the line that `ork-harness` made
//! of the name of a tool and the texts in its parameters, so this goes by the shape of that line.
//! There a second command on a new line looks like more arguments, and a description can follow.
//! Whatever is not certain to be a look gets a line of its own in the activity.

const PAUSE: &str = "sleep";

/// What stands between two commands in a line.
const SEPARATORS: [char; 3] = ['&', ';', '|'];

/// Commands that show how something stands.
const LOOKS: [&str; 7] = [
    "git status", "git diff --stat", "ork status", PAUSE, "gh pr checks", "gh run view",
    "gh run watch",
];

/// What can stand beside one of them, because it only goes somewhere or shows a part of the output.
const ASIDES: [&str; 6] = ["cd", "echo", "grep", "head", "tail", "wc"];

/// The tools that read what a command in the background has written: two names of Claude Code, and
/// that of Antigravity.
const READERS: [&str; 3] = ["BashOutput", "TaskOutput", "command_status"];

/// Programs and tools that show a file. Claude Code also keeps that output in one.
const SHOWS_FILE: [&str; 4] = ["Read", "cat", "head", "tail"];

/// More that only shows something. A worker that waits goes through some of these in turn.
const SHOWS: [&str; 7] = ["cat", "curl", "date", "jq", "ls", "pgrep", "ps"];

/// The options of `curl` that send nothing and write no file.
const CURL_READS: [&str; 6] = [
    "--fail", "--head", "--location", "--max-time", "--show-error", "--silent",
];

/// The tools that run a command: of Claude Code, `OpenCode`, Codex and Antigravity. Kiro
/// has a description of the command in this place.
const SHELLS: [&str; 4] = ["Bash", "bash", "command_execution", "run_command"];

pub(super) fn is_routine(call: &str) -> bool {
    let (tool, rest) = call.split_once(' ').unwrap_or((call, ""));
    if call.ends_with("...") {
        // What was cut off can be anything.
        false
    } else if SHELLS.contains(&tool) {
        only_looks(without_shell(rest))
    } else {
        READERS.contains(&tool) || reads_output(call) || is_described_look(call)
    }
}

/// True for a call that changes nothing, as far as that can be seen.
pub(super) fn is_quiet(call: &str) -> bool {
    let (tool, rest) = call.split_once(' ').unwrap_or((call, ""));
    let is_cut = call.ends_with("...");
    is_routine(call)
        || tool == "Read"
        || !is_cut && SHELLS.contains(&tool) && all_parts(without_shell(rest), shown)
}

/// True if `curl` could do more with these arguments than to show an answer.
fn sends(arguments: &str) -> bool {
    let arguments = arguments.replace("-o /dev/null", "");
    let is_harmless = |option: &str| {
        let letters = option.trim_start_matches('-');
        CURL_READS.contains(&option)
            || !option.starts_with("--") && letters.chars().all(|it| "sSfILkmviw".contains(it))
    };
    let mut options = arguments.split(' ').filter(|word| word.starts_with('-'));
    options.any(|option| !is_harmless(option))
}

/// True for a call that does nothing but wait.
pub(super) fn is_pause(call: &str) -> bool {
    let mut words = call.split(' ').map(|word| word.trim_matches(['\'', '"']));
    is_routine(call) && words.any(|word| word == PAUSE) && !names_another_look(call)
}

fn names_another_look(call: &str) -> bool {
    LOOKS
        .iter()
        .any(|look| *look != PAUSE && call.contains(look))
}

/// Codex shows the shell around a command.
fn without_shell(line: &str) -> &str {
    let mut words = line.splitn(3, ' ');
    match (words.next(), words.next(), words.next()) {
        (Some(shell), Some("-c" | "-lc"), Some(script)) if shell.ends_with("sh") => {
            script.trim_matches(['\'', '"'])
        }
        _ => line,
    }
}

/// A line of Kiro: a description, and the command behind it.
fn is_described_look(call: &str) -> bool {
    let is_prose = |text: &str| {
        let is_letter = |letter: char| letter.is_alphanumeric() || " ,:'#-".contains(letter);
        text.chars().all(is_letter) && text.split_whitespace().count() > 1
    };
    let mut starts = LOOKS.iter().flat_map(|look| call.match_indices(look));
    starts.any(|(start, _)| {
        let (description, command) = call.split_at(start);
        description.ends_with(' ') && is_prose(description) && only_looks(command)
    })
}

/// True when there is a look in this line, and nothing that could be more than that.
fn only_looks(line: &str) -> bool {
    let mut parts = line.split(SEPARATORS).map(str::trim);
    parts.any(|part| look(part).is_some())
        && all_parts(line, |part| look(part).or_else(|| after(part, &ASIDES)))
}

/// The arguments of a command that looks at how something stands.
fn look(part: &str) -> Option<&str> {
    let file = || after(part, &SHOWS_FILE).filter(|_| reads_output(part));
    after(part, &LOOKS).or_else(file)
}

/// The arguments of a command that shows something and changes nothing.
fn shown(part: &str) -> Option<&str> {
    let known = after(part, &LOOKS).or_else(|| after(part, &ASIDES));
    let known = known.or_else(|| after(part, &SHOWS));
    known.filter(|it| !part.starts_with("curl") || !sends(it))
}

/// True if each command in this line is a known one, for which the function returns its arguments, and
/// nothing else stands there.
fn all_parts(line: &str, arguments: impl Fn(&str) -> Option<&str>) -> bool {
    let line = line
        .replace("2>&1", "")
        .replace("2>/dev/null", "")
        .replace("> /dev/null", "");
    if line.contains(['>', '<', '`']) || line.contains("$(") {
        return false;
    }
    let mut parts = line.split(SEPARATORS).map(str::trim);
    parts.all(|part| {
        part.is_empty() || arguments(part).is_some_and(|it| has_no_second_command(part, it))
    })
}

/// What stands behind the one of these commands that a line begins with.
fn after<'line>(line: &'line str, commands: &[&str]) -> Option<&'line str> {
    let rest = commands.iter().find_map(|it| line.strip_prefix(it))?;
    (rest.is_empty() || rest.starts_with(' ')).then_some(rest)
}

fn reads_output(line: &str) -> bool {
    let is_output = |word: &str| word.contains("/tasks/") && word.ends_with(".output");
    after(line, &SHOWS_FILE).is_some_and(|it| it.split(' ').any(is_output))
}

/// One plain word can be an argument, as in `git diff --stat main`. Two can be a command.
fn has_no_second_command(command: &str, arguments: &str) -> bool {
    let is_plain = |word: &&str| {
        let is_name = |letter: char| letter.is_ascii_lowercase() || "-_".contains(letter);
        word.starts_with("./") || !word.starts_with('-') && word.chars().all(is_name)
    };
    let words = arguments.split_whitespace();
    let mut words = words.take_while(|word| !is_title(word));
    match command.split(' ').next() {
        Some("cd") => words.nth(1).is_none(),
        Some(PAUSE) => !words.any(|word| is_plain(&word)),
        _ => words.filter(is_plain).count() <= 1,
    }
}

/// How a description begins, as in "Show the state". No argument of these commands looks like that.
fn is_title(word: &str) -> bool {
    let mut letters = word.chars();
    letters.next().is_some_and(char::is_uppercase) && letters.next().is_none_or(char::is_lowercase)
}

//! What a command is to the gate, judged by its words.
//!
//! A command that is not recognised is not heavy. Missing one costs some speed, while refusing a
//! light one stops an agent for nothing.

use std::path::Path;

use crate::shell;
use crate::tools::{self, has, is_endless, is_name, judge, package_options};

/// `sh -c "sh -c ..."` is followed this far.
const MAX_SCRIPTS: usize = 3;

/// Words of the shell that may stand before a command.
const KEYWORDS: &[&str] = &[
    "!", "do", "elif", "else", "if", "then", "until", "while", "{",
];
/// Programs that run the command behind the word `run` or `exec`.
const RUNNERS: &[&str] = &["bundle", "coverage", "hatch", "pipenv", "poetry", "uv"];
const RUNNER_VALUES: &[&str] = &[
    "--allow-insecure-host", "--cache-dir", "--color", "--concurrency", "--config",
    "--config-file", "--config-setting", "--context", "--data-dir", "--data-file",
    "--default-index", "--directory", "--env", "--env-file", "--exclude-newer", "--extra",
    "--extra-index-url", "--find-links", "--fork-strategy", "--gemfile", "--group", "--include",
    "--index", "--index-strategy", "--index-url", "--keyring-provider", "--link-mode",
    "--no-binary-package", "--no-build-isolation-package", "--no-build-package", "--no-extra",
    "--no-group", "--omit", "--only-group", "--package", "--prerelease", "--project",
    "--pypi-mirror", "--python", "--rcfile", "--refresh-package", "--reinstall-package",
    "--resolution", "--save-signal", "--source", "--upgrade-package", "--with", "--with-editable",
    "--with-requirements", "-C", "-P", "-e", "-f", "-i", "-p",
];
/// Options with which `uv run` changes what the project depends on first.
const UPGRADES: &[&str] = &["--upgrade", "--upgrade-package", "-P", "-U"];
const SHELLS: &[&str] = &["bash", "dash", "sh", "zsh"];

/// Options of an interpreter that are followed by a value.
const INTERPRETER_VALUES: &[&str] = &[
    "--conditions", "--import", "--loader", "--require", "-C", "-W", "-X", "-r",
];

/// Those of `yarn workspaces foreach`.
const EACH_VALUES: &[&str] = &["--exclude", "--from", "--include", "--jobs", "-j"];

/// What a command is to the gate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    /// A whole test suite, a production build or a check of a whole project.
    Heavy,
    /// A smaller test, build or check, or a script or a task whose name says no more than that it
    /// is one.
    Light,
    /// Anything else, and whatever keeps running: inside the gate it would let nobody else in.
    Other,
}

/// What a command is, given as its words.
pub fn kind(command: &[String]) -> Kind {
    let words = unwrapped(command);
    gated(words).map_or_else(|| target_kind(&resolve(words)), kind)
}

/// The first goal or task in `command` that makes a multi-task tool run something other than a
/// test, a build or a check.
pub fn unexpected_task(command: &[String]) -> Option<String> {
    let words = unwrapped(command);
    gated(words).map_or_else(|| target_rejected(&resolve(words)), unexpected_task)
}

/// The tool in `command` and what it does, without leading assignments, options or arguments.
pub fn summary(command: &[String]) -> String {
    let words = unwrapped(command);
    gated(words).map_or_else(|| describe_target(words, &resolve(words)), summary)
}

/// The first heavy command in a shell command line that is not behind the gate of the program with
/// the given name, as it was written.
pub fn heavy(line: &str, gate: &str) -> Option<String> {
    first_heavy(line, gate, MAX_SCRIPTS)
}

/// A command in a shell command line, without what only wraps it.
#[derive(Debug, Eq, PartialEq)]
pub struct Plain {
    pub words: Vec<String>,
    /// Tells the shells apart that run the commands: what starts with that of another command runs in
    /// the same shell or below it, and does not change the directory of the one above.
    pub shell: Vec<usize>,
}

/// Each command in a shell command line. A script for another shell counts as the commands in it.
pub fn commands(line: &str) -> Vec<Plain> {
    plain(line, &[], MAX_SCRIPTS)
}

fn plain(line: &str, outer: &[usize], scripts: usize) -> Vec<Plain> {
    let each = |(index, command): (usize, &shell::Command)| {
        let words = unwrapped(&command.words);
        let shell = [outer, &command.shell].concat();
        match (script(words), scripts.checked_sub(1)) {
            (Some(script), Some(left)) => {
                // Far from every place in the line, where the other ones start.
                let own = [&*shell, &[usize::MAX - index]].concat();
                plain(script, &own, left)
            }
            _ => vec![Plain {
                words: words.to_vec(),
                shell,
            }],
        }
    };
    let found = shell::commands(line);
    found.iter().enumerate().flat_map(each).collect()
}

fn first_heavy(line: &str, gate: &str, scripts: usize) -> Option<String> {
    shell::commands(line).iter().find_map(|command| {
        let mut start = start(&command.words);
        let mut words = unwrapped(start);
        if words.first().is_some_and(|first| program(first) != gate)
            && let Some(behind) = gated(words)
        {
            // An ork with another name has a gate of its own, which keeps nobody out of this one.
            start = self::start(behind);
            words = unwrapped(start);
        }
        if let Some(script) = script(words) {
            return first_heavy(script, gate, scripts.checked_sub(1)?);
        }
        let in_front = command.words.len() - start.len();
        (target_kind(&resolve(words)) == Kind::Heavy)
            .then(|| command.source_after(in_front).to_owned())
    })
}

/// A command without the assignments and words of the shell in front of it. The gate goes here:
/// before a `timeout`, which would run out while the command waits for its turn.
fn start(mut words: &[String]) -> &[String] {
    while let [first, rest @ ..] = words {
        words = match first.as_str() {
            // It looks a command up without running it.
            "command" if has(rest, &["-V", "-v"]) => &[],
            "command" | "exec" | "time" => after_options(rest, &["-a"]),
            word if KEYWORDS.contains(&word) || is_assignment(word) => rest,
            _ => return words,
        };
    }
    words
}

/// The command itself, without wrappers such as `timeout` either.
fn unwrapped(words: &[String]) -> &[String] {
    let mut words = start(words);
    while let [first, rest @ ..] = words {
        let name = program(first);
        // Programs that run the command behind them, with their options that are followed by a value.
        // `sudo` is left out: nobody who lets agents use the gate has let them do that.
        let values: &[&str] = match name {
            "caffeinate" => &["-t", "-w"],
            "env" => &["-C", "-u"],
            "gtimeout" | "timeout" => &["-k", "-s"],
            "nice" => &["-n"],
            "time" => &["-o"],
            "corepack" | "nohup" => &[],
            _ => break,
        };
        let command = after_options(rest, values);
        if name == "env" && in_front(rest, command).iter().any(|it| is_split(it)) {
            return &[];
        }
        let has_duration = name.ends_with("timeout");
        words = start(command.get(usize::from(has_duration)..).unwrap_or_default());
    }
    words
}

/// `env -S` makes a whole command out of the text behind it, which nobody could judge.
fn is_split(option: &str) -> bool {
    let is_long = option.starts_with("--");
    option.starts_with("--s") || !is_long && option.starts_with('-') && option.contains('S')
}

fn is_assignment(word: &str) -> bool {
    let is_variable = |name: &str| {
        name.chars()
            .all(|letter| letter.is_ascii_alphanumeric() || letter == '_')
    };
    word.split_once('=')
        .is_some_and(|(name, _)| !name.is_empty() && is_variable(name))
}

/// The script in `sh -c script`.
fn script(words: &[String]) -> Option<&str> {
    let (shell, arguments) = words.split_first()?;
    let runs_a_script = |option: &String| {
        option
            .strip_prefix('-')
            .is_some_and(|letters| !letters.starts_with('-') && letters.contains('c'))
    };
    let position = arguments.iter().position(runs_a_script)?;
    let script = arguments.get(position + 1)?;
    SHELLS.contains(&program(shell)).then_some(script)
}

/// The name of a program without its directory, and without the extension of a JavaScript file. Empty
/// for a word that can be code.
fn program(word: &str) -> &str {
    if !is_name(word) {
        return "";
    }
    let name = Path::new(word)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    [".js", ".cjs", ".mjs"]
        .iter()
        .find_map(|extension| name.strip_suffix(extension))
        .unwrap_or(name)
}

/// The command behind `ork gate --`.
fn gated(words: &[String]) -> Option<&[String]> {
    let [first, command, rest @ ..] = words else {
        return None;
    };
    let is_gate = program(first).starts_with("ork") && command == "gate";
    let end_of_options = rest.iter().position(|word| word == "--")?;
    rest.get(end_of_options + 1..).filter(|_| is_gate)
}

enum Target<'words> {
    Tool(&'words str, &'words str, &'words [String]),
    Playwright(&'words [String]),
    PackageScript(&'words str, &'words str, &'words [String]),
    RunnerTask(&'words str, &'words str, &'words [String]),
    InterpreterTest(&'words str, &'words [String]),
    None,
}

fn target_kind(target: &Target<'_>) -> Kind {
    match target {
        Target::Tool(raw, name, args) => {
            tools::tool(name, args).unwrap_or_else(|| tools::own_script(raw, args))
        }
        Target::Playwright(options) => {
            let test = [&["test".to_owned()], *options].concat();
            tools::tool("playwright", &test).unwrap_or(Kind::Other)
        }
        Target::PackageScript(manager, script, args) => {
            tools::package_script(manager, script, args)
        }
        Target::RunnerTask(_, task, args) => judge(args, tools::is_check_goal(task), false),
        Target::InterpreterTest(_, args) => judge(args, true, false),
        Target::None => Kind::Other,
    }
}

fn target_rejected(target: &Target<'_>) -> Option<String> {
    match target {
        Target::Tool(_, name, args) => tools::rejected_task(name, args),
        _ => None,
    }
}

fn describe_target(words: &[String], target: &Target<'_>) -> String {
    match target {
        Target::Tool(raw, name, args) => tools::describe_tool(name, raw, args),
        Target::Playwright(_) => "playwright test".to_owned(),
        Target::PackageScript(by, name, _) | Target::RunnerTask(by, name, _) => {
            tools::goal_word(name).map_or_else(|| (*by).to_owned(), |word| format!("{by} {word}"))
        }
        Target::InterpreterTest(interp, _) => format!("{interp} --test"),
        Target::None => words
            .first()
            .map_or_else(String::new, |w| program(without_version(w)).to_owned()),
    }
}

fn resolve(words: &[String]) -> Target<'_> {
    let Some((first, arguments)) = words.split_first() else {
        return Target::None;
    };
    let first = without_version(first);
    match program(first) {
        "" => Target::None,
        by @ ("bunx" | "npx" | "pnpx") => resolve(after_options(arguments, package_options(by))),
        "bun" | "npm" | "pnpm" | "yarn" => package_target(program(first), arguments),
        name if RUNNERS.contains(&name) => runner_target(name, arguments),
        name if name == "node" || name.starts_with("python") || SHELLS.contains(&name) => {
            let rest = after_options(arguments, INTERPRETER_VALUES);
            let options = in_front(arguments, rest);
            if script(words).is_some() || holds_code(options, name) || is_endless(options) {
                Target::None
            } else if has(options, &["--test"]) {
                Target::InterpreterTest(name, arguments)
            } else {
                resolve(rest)
            }
        }
        name => Target::Tool(first, name, arguments),
    }
}

/// What `uv run` and its like start: a program, or a script that the project gave a name.
fn runner_target<'words>(runner: &'words str, arguments: &'words [String]) -> Target<'words> {
    let rest = match after_options(arguments, RUNNER_VALUES) {
        [word, rest @ ..] if word == "run" || word == "exec" => rest,
        _ => return Target::None,
    };
    let command = after_options(rest, RUNNER_VALUES);
    if has(in_front(rest, command), UPGRADES) {
        return Target::None;
    }
    match resolve(unwrapped(command)) {
        Target::Tool(raw, name, args)
            if tools::tool(name, args).is_none()
                && tools::own_script(raw, args) == Kind::Other
                && !raw.contains('/') =>
        {
            Target::RunnerTask(runner, raw, args)
        }
        inner => inner,
    }
}

/// True when one of the options holds code, or makes the interpreter read it from its input.
fn holds_code(options: &[String], interpreter: &str) -> bool {
    // The letters that do so, and those that take the rest of the word, as in `-Werror`.
    let (code, with_value) = match interpreter {
        "bun" => ("ep", ""),
        "node" => ("ceip", ""),
        name if name.starts_with("python") => ("ci", "WXm"),
        _ => ("cs", ""),
    };
    let is_code = |option: &String| {
        let short = option.strip_prefix('-');
        short
            .filter(|letters| !letters.starts_with('-'))
            .is_some_and(|letters| {
                let mut letters = letters.chars().take_while(|it| !with_value.contains(*it));
                // A dash alone stands for the input.
                option == "-" || letters.any(|letter| code.contains(letter))
            })
    };
    has(options, &["--eval", "--interactive", "--print"]) || options.iter().any(is_code)
}

fn package_target<'words>(manager: &'words str, arguments: &'words [String]) -> Target<'words> {
    let options = package_options(manager);
    let command = after_options(arguments, options);
    let front = in_front(arguments, command);
    // Bun is an interpreter too.
    let bad = manager == "bun" && (holds_code(front, manager) || is_endless(front));
    let Some((first, rest)) = command.split_first().filter(|_| !bad) else {
        return Target::None;
    };
    match first.as_str() {
        // "yarn workspace NAME ..." names the package without a dash.
        "workspace" => package_target(manager, rest.get(1..).unwrap_or_default()),
        "foreach" => package_target(manager, after_options(rest, EACH_VALUES)),
        "run" | "run-script" | "workspaces" => match after_options(rest, options) {
            [name, options @ ..]
                if name == "playwright" && options.iter().all(|it| it.starts_with('-')) =>
            {
                Target::Playwright(options)
            }
            _ => package_target(manager, rest),
        },
        "dlx" | "exec" | "x" => resolve(after_options(rest, options)),
        "t" | "tst" => Target::PackageScript(manager, "test", rest),
        name if !is_name(name) => Target::None,
        name if tools::tool(name, rest).is_some() => Target::Tool(name, name, rest),
        name => Target::PackageScript(manager, name, rest),
    }
}

/// A package without the version behind its name. The `@` of a scope has a slash behind it, as in
/// `@scope/tool`.
fn without_version(package: &str) -> &str {
    match package.rsplit_once('@') {
        Some((name, version)) if !version.contains('/') => name,
        _ => package,
    }
}

/// The arguments that are in front of the last ones.
fn in_front<'words>(arguments: &'words [String], last: &[String]) -> &'words [String] {
    let count = arguments.len().saturating_sub(last.len());
    arguments.get(..count).unwrap_or_default()
}

/// The arguments after any options in front, given those that take a value. An option is no value.
pub(crate) fn after_options<'words>(
    mut arguments: &'words [String],
    values: &[&str],
) -> &'words [String] {
    while let [option, rest @ ..] = arguments {
        if !option.starts_with('-') {
            break;
        }
        let has_value = values.contains(&option.as_str())
            && rest.first().is_some_and(|value| !value.starts_with('-'));
        arguments = rest.get(usize::from(has_value)..).unwrap_or_default();
    }
    arguments
}

#[cfg(test)]
mod tests;

/// Allow a session to check its state and save a note without starting further work.
pub fn during_pause(line: &str, gate: &str) -> bool {
    let commands = shell::commands(line);
    let [command] = commands.as_slice() else {
        return false;
    };
    match command.words.as_slice() {
        [tool, status] if status == "status" => {
            matches!(program(tool), "git") || program(tool) == gate
        }
        [tool, verb, flag, _] => program(tool) == gate && verb == "gate" && flag == "--checkpoint",
        _ => false,
    }
}

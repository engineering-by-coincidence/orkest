//! What makes a run of each known tool heavy, judged by its arguments, and what a script or a task
//! says by its name.

mod options;

use std::path::Path;

use crate::kind::{Kind, after_options};
pub(crate) use options::package_options;
use options::{
    CARGO_PARTS, CARGO_TEST_VALUES, CARGO_VALUES, ESLINT_VALUES, INFORMATION, MOCHA_VALUES,
    NARROWING, PYTEST_VALUES, TEST_VALUES, TSC_VALUES, runner_numeric_options, runner_options,
    subcommand_options,
};

/// With more files than this, a run that names its files is as heavy as a whole one.
const MANY_FILES: usize = 10;

/// Programs that only ever check, whatever they are told.
const CHECKERS: &[&str] = &[
    "mypy", "nox", "oxlint", "prettier", "pyright", "rspec", "ruff", "tox", "vue-tsc",
];
/// Build tools whose first positional word is the subcommand, followed by package or file targets.
const SUBCOMMAND_TOOLS: &[&str] = &["bazel", "bazelisk", "deno", "dotnet", "go", "swift"];
/// Build and task runners that can run several goals or tasks in one go.
const TASK_RUNNERS: &[&str] = &[
    "gmake", "gradle", "gradlew", "just", "lerna", "make", "mvn", "mvnw", "nx", "task", "turbo",
    "xcodebuild",
];

/// Words that say, in the name of a script, that it is a test.
const TESTS: &[&str] = &[
    "e2e", "jest", "mocha", "playwright", "pytest", "test", "tests", "unittest", "vitest",
];
/// And those that say that it is a build or a check.
const CHECKS: &[&str] = &[
    "build", "check", "checks", "eslint", "lint", "tsc", "typecheck", "types",
];
/// More of them, for the tasks of build tools.
const STEPS: &[&str] = &[
    "analyze", "assemble", "compile", "package", "validate", "verify", "vet",
];
/// Words behind the name of a test that say what is done with it instead.
const NO_TEST: &[&str] = &["codegen", "debug", "install", "open", "report", "ui"];
/// Words that say a goal does something other than testing, building or checking.
const NOT_A_CHECK: &[&str] = &[
    "archive", "codegen", "debug", "deploy", "exec", "export", "install", "migrate", "open",
    "publish", "push", "release", "report", "ship", "upload",
];
/// Words that say that it keeps running.
const ENDLESS: &[&str] = &["dev", "serve", "start", "watch"];

/// A project itself, and the directories in it that hold all tests, alone or beside the code.
const SUITES: &[&str] = &["", ".", "__tests__", "e2e", "spec", "src", "test", "tests"];

/// Heavy or light, for a check that runs to its end.
pub(crate) fn judge(arguments: &[String], is_check: bool, is_whole: bool) -> Kind {
    if !is_check || is_endless(arguments) {
        Kind::Other
    } else if is_whole && !has(arguments, INFORMATION) {
        Kind::Heavy
    } else {
        Kind::Light
    }
}

/// What a run of a known tool is, and nothing for any other program.
pub(crate) fn tool(name: &str, arguments: &[String]) -> Option<Kind> {
    let arguments = strip_separator(arguments);
    let kind = match name {
        "cargo" => cargo(arguments),
        "pytest" => judge(arguments, true, is_whole(arguments, PYTEST_VALUES)),
        "unittest" => {
            let discovers =
                arguments.is_empty() || arguments.iter().any(|argument| argument == "discover");
            let is_whole = discovers && !has(arguments, &["--pattern", "-k", "-p"]);
            judge(arguments, true, is_whole)
        }
        name if CHECKERS.contains(&name) => judge(arguments, true, false),
        name if SUBCOMMAND_TOOLS.contains(&name) => {
            judge(arguments, subcommand_tool(name, arguments).is_ok(), false)
        }
        name if TASK_RUNNERS.contains(&name) => {
            judge(arguments, task_runner_goals(name, arguments).is_ok(), false)
        }
        name => return javascript(name, arguments),
    };
    Some(kind)
}

/// The first goal or task of a multi-task tool that is not a test, a build or a check.
pub(crate) fn rejected_task(name: &str, arguments: &[String]) -> Option<String> {
    let arguments = strip_separator(arguments);
    if TASK_RUNNERS.contains(&name) {
        return task_runner_goals(name, arguments).err().flatten();
    }
    if name == "deno" {
        return subcommand_tool(name, arguments).err().flatten();
    }
    None
}

/// The tool and its recognised safe action, without assignments, options or target paths.
pub(crate) fn describe_tool(name: &str, raw: &str, arguments: &[String]) -> String {
    let arguments = strip_separator(arguments);
    match name {
        "cargo" => describe_cargo(arguments),
        name if SUBCOMMAND_TOOLS.contains(&name) => subcommand_tool(name, arguments)
            .map_or_else(|_| name.to_owned(), |action| format!("{name} {action}")),
        name if TASK_RUNNERS.contains(&name) => task_runner_goals(name, arguments)
            .ok()
            .and_then(|goals| goals.iter().find_map(|goal| goal_word(goal)))
            .map_or_else(|| name.to_owned(), |word| format!("{name} {word}")),
        "playwright" => "playwright test".to_owned(),
        "cypress" => "cypress run".to_owned(),
        "next" | "storybook" | "vite" => format!("{name} build"),
        "vitest" => match arguments.first().map_or("", String::as_str) {
            sub @ ("bench" | "list" | "related" | "run") => format!("vitest {sub}"),
            _ => "vitest".to_owned(),
        },
        _ if tool(name, arguments).is_some() => name.to_owned(),
        _ => describe_own_script(raw, name, arguments),
    }
}

fn strip_separator(arguments: &[String]) -> &[String] {
    // A package manager keeps this one for itself, as in `npm run webpack -- serve`.
    match arguments {
        [separator, rest @ ..] if separator == "--" => rest,
        all => all,
    }
}

fn subcommand_tool(name: &str, arguments: &[String]) -> Result<String, Option<String>> {
    let options = subcommand_options(name);
    let [sub, rest @ ..] = after_options(arguments, options) else {
        return Err(None);
    };
    match (name, sub.as_str()) {
        ("bazel" | "bazelisk", "build" | "check" | "test")
        | ("go", "build" | "test" | "vet")
        | ("dotnet" | "swift", "build" | "test")
        | ("deno", "bench" | "check" | "lint" | "test") => Ok(sub.clone()),
        ("deno", "fmt") if has(arguments, &["--check"]) => Ok("fmt".to_owned()),
        ("deno", "task") => match after_options(rest, options).first() {
            Some(task) if is_check_goal(task) => {
                Ok(goal_word(task).map_or_else(|| "task".to_owned(), |w| format!("task {w}")))
            }
            Some(task) => Err(Some(task.clone())),
            None => Err(None),
        },
        _ => Err(None),
    }
}

fn task_runner_goals(name: &str, arguments: &[String]) -> Result<Vec<String>, Option<String>> {
    if name == "just" && has(arguments, &["--command", "--shell", "-c"]) {
        return Err(None);
    }
    let scope = (name == "task")
        .then(|| arguments.split(|a| a == "--").next())
        .flatten()
        .unwrap_or(arguments);
    let words = task_words(name, scope);
    match name {
        "lerna" => match words.as_slice() {
            ["run", rest @ ..] => validate_goals(rest.iter().flat_map(|w| w.split(',')), |s| s),
            _ => Err(words.first().map(|w| (*w).to_owned())),
        },
        "nx" => match words.as_slice() {
            ["affected" | "run-many", ..] => {
                validate_goals(flag_targets(scope).iter().map(String::as_str), |s| s)
            }
            ["run", spec, ..] => {
                validate_goals([*spec], |s| s.split_once(':').map_or("", |(_, t)| t))
            }
            [target, ..] => validate_goals([*target], |s| s),
            [] => Err(None),
        },
        "turbo" => {
            let tasks = words.strip_prefix(&["run"]).unwrap_or(&words);
            validate_goals(tasks.iter().copied(), |s| {
                s.rsplit_once('#').map_or(s, |(_, t)| t)
            })
        }
        "gradle" | "gradlew" | "mvn" | "mvnw" => {
            validate_goals(words, |s| s.rsplit(':').next().unwrap_or(s))
        }
        _ => validate_goals(words, |s| s),
    }
}

fn flag_targets(arguments: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    let mut take_next = false;
    for arg in arguments {
        if std::mem::take(&mut take_next) {
            found.extend(arg.split(',').map(str::to_owned));
        } else if matches!(arg.as_str(), "-t" | "--target" | "--targets") {
            take_next = true;
        } else if let Some(v) = arg
            .strip_prefix("--target=")
            .or_else(|| arg.strip_prefix("--targets="))
        {
            found.extend(v.split(',').map(str::to_owned));
        }
    }
    found
}

fn task_words<'args>(name: &str, arguments: &'args [String]) -> Vec<&'args str> {
    let (values, numeric) = (runner_options(name), runner_numeric_options(name));
    let (mut words, mut skip_any, mut skip_num) = (Vec::new(), false, false);
    for arg in arguments.iter().map(String::as_str) {
        if std::mem::take(&mut skip_any) || (std::mem::take(&mut skip_num) && is_number(arg)) {
            continue;
        }
        skip_num = numeric.contains(&arg);
        skip_any = values.contains(&arg);
        if !arg.starts_with('-') {
            words.push(arg);
        }
    }
    words
}

fn validate_goals<'words>(
    goals: impl IntoIterator<Item = &'words str>,
    extract: impl Fn(&'words str) -> &'words str,
) -> Result<Vec<String>, Option<String>> {
    let (mut actions, mut has_check) = (Vec::new(), false);
    for raw in goals {
        match (!raw.is_empty() && !raw.contains('=')).then(|| extract(raw)) {
            Some("clean") => actions.push("clean".to_owned()),
            Some(goal) if is_check_goal(goal) => {
                has_check = true;
                actions.push(goal.to_owned());
            }
            _ => return Err(Some(raw.to_owned())),
        }
    }
    if has_check {
        return Ok(actions);
    }
    Err(actions.into_iter().next())
}

fn cargo(arguments: &[String]) -> Kind {
    let (command, own, for_tests) = split_cargo(arguments);
    let mut names = targets(own, CARGO_VALUES).chain(targets(for_tests, CARGO_TEST_VALUES));
    let is_whole = !has(own, CARGO_PARTS);
    let (is_check, is_whole) = match command {
        "t" | "test" => (true, is_whole && names.next().is_none()),
        "b" | "build" => (true, is_whole && has(own, &["--release", "-r"])),
        "xtask" => {
            let task = names.next();
            let tests_all = task == Some("test") && is_whole && names.next().is_none();
            (task.is_some_and(is_check_goal), tests_all)
        }
        "bench" | "c" | "check" | "clippy" | "doc" | "fmt" | "nextest" => (true, false),
        _ => (false, false),
    };
    judge(own, is_check, is_whole)
}

fn describe_cargo(arguments: &[String]) -> String {
    let (command, own, _) = split_cargo(arguments);
    match command {
        "b" | "build" => "cargo build".to_owned(),
        "c" | "check" => "cargo check".to_owned(),
        "t" | "test" => "cargo test".to_owned(),
        sub @ ("bench" | "clippy" | "doc" | "fmt" | "nextest") => format!("cargo {sub}"),
        "xtask" => targets(own, CARGO_VALUES)
            .next()
            .filter(|t| is_check_goal(t))
            .and_then(goal_word)
            .map_or_else(|| "cargo xtask".to_owned(), |w| format!("cargo xtask {w}")),
        _ => "cargo".to_owned(),
    }
}

fn split_cargo(arguments: &[String]) -> (&str, &[String], &[String]) {
    let arguments = match arguments {
        [toolchain, rest @ ..] if toolchain.starts_with('+') => rest,
        all => all,
    };
    let (command, arguments) = match after_options(arguments, CARGO_VALUES) {
        [nextest, run, rest @ ..] if nextest == "nextest" && run == "run" => ("test", rest),
        [command, rest @ ..] => (command.as_str(), rest),
        [] => return ("", &[], &[]),
    };
    // Cargo's own arguments end at "--". Behind it, a name picks some of the tests as well.
    let mut halves = arguments.splitn(2, |argument| argument == "--");
    let own = halves.next().unwrap_or_default();
    let for_tests = halves.next().unwrap_or_default();
    (command, own, for_tests)
}

fn javascript(name: &str, arguments: &[String]) -> Option<Kind> {
    let subcommand = arguments.first().map_or("", String::as_str);
    let after = arguments.get(1..).unwrap_or_default();
    let tests = |arguments: &[String]| is_whole(arguments, TEST_VALUES) && !has(arguments, &["-o"]);
    let (is_check, is_whole) = match name {
        // Type checking a few named files is quick; a project is not.
        "tsc" => {
            let is_code = |target: &str| {
                is_file(target) && Path::new(target).extension() != Some("json".as_ref())
            };
            (true, !targets(arguments, TSC_VALUES).any(is_code))
        }
        "eslint" => {
            let broad = |target: &str| !is_file(target) && !target.contains('$');
            let is_whole =
                is_whole(arguments, ESLINT_VALUES) || targets(arguments, ESLINT_VALUES).any(broad);
            (true, is_whole && !has(arguments, &["--stdin"]))
        }
        "jest" => (true, tests(arguments)),
        "mocha" => (true, is_whole(arguments, MOCHA_VALUES)),
        "vitest" => match subcommand {
            "dev" | "init" | "watch" => (false, false),
            "list" => (true, false),
            "bench" | "related" | "run" => (true, tests(after)),
            _ => (true, tests(arguments)),
        },
        // Somebody has to step through the test then.
        "playwright" if has(after, &["--debug"]) => (false, false),
        "playwright" => (subcommand == "test", tests(after)),
        "cypress" => (subcommand == "run", false),
        "next" | "storybook" | "vite" => (subcommand == "build", true),
        // The bundlers build unless told otherwise.
        "webpack" if ["s", "serve", "server", "w", "watch"].contains(&subcommand) => (false, false),
        "rollup" | "tsup" | "webpack" => (true, true),
        _ => return None,
    };
    let watches = |argument: &String| {
        let letters = argument.strip_prefix('-').unwrap_or_default();
        match name {
            // Jest takes a number of workers there. The others watch, whatever comes after it.
            "jest" => false,
            // These take several options in one, as in `rollup -cw`.
            "rollup" | "tsc" | "tsup" => {
                letters.contains('w') && letters.chars().all(|letter| letter.is_ascii_lowercase())
            }
            _ => letters == "w",
        }
    };
    let is_check = is_check && !arguments.iter().any(watches);
    let is_whole = is_whole && !has(arguments, &["-v"]);
    Some(judge(arguments, is_check, is_whole))
}

/// A package script says what it does in its name: `test`, `build:prod`, `lint`. One that is
/// named after something else first, as in `docs:build`, may be small.
pub(crate) fn package_script(manager: &str, name: &str, arguments: &[String]) -> Kind {
    // A test with one of these behind it waits for somebody or does not test, while `build:ui` does
    // build and ends.
    let mut test = parts(name).skip_while(|part| !TESTS.contains(part));
    let tests_nothing = test.any(|part| NO_TEST.contains(&part));
    let is_check = parts(name).any(names_a_check) && !says(name, ENDLESS) && !tests_nothing;
    let is_named_after_it = name == "type-check" || parts(name).next().is_some_and(names_a_check);
    let is_narrow = says(name, &["affected", "changed", "file", "related", "staged"]);
    let values = [package_options(manager), TEST_VALUES].concat();
    let is_whole = is_named_after_it && !is_narrow && is_whole(arguments, &values);
    judge(arguments, is_check, is_whole && !has(arguments, &["-v"]))
}

/// A script of the repository's own that says it checks something, as in `scripts/check.sh` or
/// `scripts/site.mjs build`.
pub(crate) fn own_script(path: &str, arguments: &[String]) -> Kind {
    let path = Path::new(path);
    let is_code = path.extension().is_some();
    let name = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let mut parts = name.split(['-', '.', '_']);
    let is_named_so = parts.any(names_a_check);
    let is_told_to = arguments.first().is_some_and(|word| names_a_check(word));
    let is_file = is_code || path.components().count() > 1;
    let is_check = is_file && is_named_so || is_code && is_told_to;
    judge(arguments, is_check, false)
}

fn describe_own_script(raw: &str, fallback: &str, arguments: &[String]) -> String {
    let file = Path::new(raw)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(fallback);
    let is_named_so = file.split(['-', '.', '_']).any(names_a_check);
    let action = arguments
        .first()
        .filter(|a| !is_named_so && names_a_check(a))
        .and_then(|a| goal_word(a));
    action.map_or_else(|| file.to_owned(), |a| format!("{file} {a}"))
}

/// True when a single task or goal name says that it tests, builds or checks, and nothing else.
pub(crate) fn is_check_goal(goal: &str) -> bool {
    if goal.is_empty() || goal.contains('=') || goal.rsplit(':').next() == Some("run") {
        return false;
    }
    let mut test = parts(goal).skip_while(|part| !TESTS.contains(part));
    let tests_nothing = test.any(|part| NO_TEST.contains(&part));
    let says_so = parts(goal).any(names_a_check) || says(goal, STEPS);
    says_so && !tests_nothing && !says(goal, ENDLESS) && !says(goal, NOT_A_CHECK)
}

/// True for a word that says that something is tested, built or checked.
fn names_a_check(word: &str) -> bool {
    TESTS.contains(&word) || CHECKS.contains(&word)
}

/// The first word of the tables that is a part of a name. It is shown to others in place of the name.
pub(crate) fn goal_word(goal: &str) -> Option<&'static str> {
    let all = [TESTS, CHECKS, STEPS];
    parts(goal).find_map(|p| all.into_iter().flatten().copied().find(|&w| w == p))
}

/// True when a part of a name is one of the words.
fn says(name: &str, words: &[&str]) -> bool {
    parts(name).any(|part| words.contains(&part))
}

fn parts(name: &str) -> impl Iterator<Item = &str> {
    name.split([':', '-', '_', '/'])
}

/// True for a command that keeps running.
fn is_endless(arguments: &[String]) -> bool {
    arguments.iter().enumerate().any(|(position, argument)| {
        let next = arguments.get(position + 1).map_or("", String::as_str);
        match argument.split_once('=').unwrap_or((argument, next)) {
            // Mocha has styles of tests there, and Turborepo styles of output.
            ("--ui", "bdd" | "exports" | "qunit" | "stream" | "tdd" | "tui") => false,
            ("--continuous" | "--ui" | "--watch" | "--watchAll", value) => value != "false",
            // With a value it is the number of workers, or a workspace.
            ("-w", value) => value.is_empty() || value.starts_with('-'),
            _ => false,
        }
    })
}

/// True when a run names no files, or so many that it hardly matters.
fn is_whole(arguments: &[String], values: &[&str]) -> bool {
    let is_part = |target: &&str| {
        let path = target.trim_start_matches("./").trim_end_matches('/');
        !SUITES.contains(&path)
    };
    match targets(arguments, values).filter(is_part).count() {
        0 => !has(arguments, NARROWING),
        named => named > MANY_FILES,
    }
}

/// Files, directories and filters: every argument that is neither an option nor its value, nor a
/// number.
fn targets<'words>(
    arguments: &'words [String],
    values: &[&str],
) -> impl Iterator<Item = &'words str> {
    let mut is_value = false;
    arguments
        .iter()
        .map(String::as_str)
        .filter(move |argument| {
            let skipped = is_value || argument.starts_with('-') || is_number(argument);
            is_value = values.contains(argument);
            !skipped
        })
}

/// A number or a percentage.
fn is_number(word: &str) -> bool {
    let mut parts = word.trim_end_matches('%').split('.');
    parts.all(|digits| digits.parse::<u64>().is_ok())
}

/// True when one of the options is present, alone or as `--option=value`.
pub(crate) fn has(arguments: &[String], options: &[&str]) -> bool {
    arguments.iter().any(|argument| {
        let option = argument
            .split_once('=')
            .map_or(argument.as_str(), |(option, _)| option);
        options.contains(&option)
    })
}

/// A single file, not a directory or a pattern.
fn is_file(target: &str) -> bool {
    Path::new(target).extension().is_some() && !target.contains(['*', '?', '{'])
}

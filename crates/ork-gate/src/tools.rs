//! What makes a run of each known tool heavy, judged by its arguments, and what a script or a task
//! says by its name.

mod options;

use std::path::Path;

use crate::kind::{Kind, after_options};
pub(crate) use options::package_options;
use options::{
    CARGO_PARTS, CARGO_TEST_VALUES, CARGO_VALUES, ENDLESS_FLAGS, ESLINT_VALUES, INFORMATION,
    MOCHA_VALUES, MORE_FLAGS, NARROWING, PYTEST_VALUES, TEST_VALUES, TSC_VALUES, WATCH_W,
    WEBPACK_NON_BUILD, WEBPACK_VALUES, runner_numeric_options, runner_options,
};

/// With more files than this, a run that names its files is as heavy as a whole one.
const MANY_FILES: usize = 10;

/// Programs that check or format, unless an option tells them to watch or serve.
const CHECKERS: &[&str] = &["oxlint", "prettier", "pyright", "rspec", "vue-tsc"];
/// Build and task runners that can run several goals or tasks in one go.
const TASK_RUNNERS: &[&str] = &[
    "gmake", "gradle", "gradlew", "lerna", "make", "mvn", "mvnw", "nx", "turbo",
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
/// Words that say a goal does something other than testing, building or checking.
const NOT_A_CHECK: &[&str] = &[
    "archive", "codegen", "debug", "delete", "deploy", "destroy", "drop", "exec", "export",
    "install", "migrate", "open", "publish", "push", "release", "remove", "report", "ship",
    "uninstall", "update", "upgrade", "upload",
];
/// Words that say that it keeps running.
const ENDLESS: &[&str] = &["dev", "preview", "repl", "serve", "start", "watch"];

/// A project itself, and the directories in it that hold all tests, alone or beside the code.
const SUITES: &[&str] = &["", ".", "__tests__", "e2e", "spec", "src", "test", "tests"];

/// Heavy or light, for a check that runs to its end.
pub(crate) fn judge(arguments: &[String], is_check: bool, is_whole: bool) -> Kind {
    if !is_check || is_endless(arguments) || has(arguments, MORE_FLAGS) {
        Kind::Other
    } else if is_whole && !has(arguments, INFORMATION) {
        Kind::Heavy
    } else {
        Kind::Light
    }
}

/// What a run of a known tool is, and nothing for any other program.
pub(crate) fn tool(name: &str, arguments: &[String]) -> Option<Kind> {
    let args = strip_separator(arguments);
    if watches(name, args) {
        return Some(Kind::Other);
    }
    let kind = match name {
        "cargo" => cargo(args),
        "pytest" => {
            let ok = !has(args, &["--pastebin", "--trace", "-f"]);
            judge(args, ok, is_whole(args, PYTEST_VALUES))
        }
        "unittest" => {
            let discovers = args.is_empty() || args.iter().any(|a| a == "discover");
            let whole = discovers && !has(args, &["--pattern", "-k", "-p"]);
            judge(args, true, whole)
        }
        "mypy" => judge(args, !has(args, &["--install-types"]), false),
        "ruff" => {
            let sub = after_options(args, &["--cache-dir", "--config"]).first();
            judge(args, sub.map(String::as_str) != Some("server"), false)
        }
        name if CHECKERS.contains(&name) => judge(args, true, false),
        name if TASK_RUNNERS.contains(&name) => {
            judge(args, task_runner_goals(name, args).is_ok(), false)
        }
        name => return javascript(name, args),
    };
    Some(kind)
}

/// The first goal or task of a multi-task tool that is not a test, a build or a check.
pub(crate) fn rejected_task(name: &str, arguments: &[String]) -> Option<String> {
    let is_runner = TASK_RUNNERS.contains(&name);
    is_runner.then(|| {
        task_runner_goals(name, strip_separator(arguments))
            .err()
            .flatten()
    })?
}

/// The tool and its recognised safe action, without assignments, options or target paths.
pub(crate) fn describe_tool(name: &str, raw: &str, arguments: &[String]) -> String {
    let args = strip_separator(arguments);
    let v_sub = after_options(args, TEST_VALUES)
        .first()
        .map_or("", String::as_str);
    match name {
        "cargo" => describe_cargo(args),
        _ if TASK_RUNNERS.contains(&name) => task_runner_goals(name, args)
            .ok()
            .and_then(|goals| goals.iter().find_map(|goal| goal_word(goal)))
            .map_or_else(|| name.to_owned(), |word| format!("{name} {word}")),
        "playwright" => "playwright test".to_owned(),
        "cypress" => "cypress run".to_owned(),
        "next" | "storybook" | "vite" => format!("{name} build"),
        "vitest" if matches!(v_sub, "bench" | "list" | "related" | "run" | "typecheck") => {
            format!("vitest {v_sub}")
        }
        _ if tool(name, args).is_some() => name.to_owned(),
        _ => describe_own_script(raw, name, args),
    }
}

// A package manager keeps this one for itself, as in `npm run webpack -- serve`.
fn strip_separator(args: &[String]) -> &[String] {
    let skip = args.first().is_some_and(|s| s == "--");
    args.get(usize::from(skip)..).unwrap_or_default()
}

fn task_runner_goals(name: &str, args: &[String]) -> Result<Vec<String>, Option<String>> {
    let bad = match name {
        "gmake" | "make" => has(args, &["--eval"]) || args.iter().any(|a| a.starts_with("-E")),
        "gradle" | "gradlew" => has(args, &["--scan"]),
        _ => false,
    };
    if bad {
        return Err(None);
    }
    let words = task_words(name, args);
    match name {
        "lerna" => match words.as_slice() {
            ["run", rest @ ..] => validate_goals(rest.iter().flat_map(|w| w.split(',')), |s| s),
            _ => Err(words.first().map(|w| (*w).to_owned())),
        },
        "nx" => match words.as_slice() {
            ["affected" | "run-many", ..] => validate_goals(flag_targets(args), |s| s),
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

fn flag_targets(args: &[String]) -> Vec<&str> {
    let (mut found, mut taking) = (Vec::new(), false);
    for arg in args.iter().map(String::as_str) {
        if let Some(rest) = arg.strip_prefix('-') {
            taking = matches!(rest, "t" | "-target" | "-targets");
            let prefixes = ["t=", "-target=", "-targets="];
            if let Some(v) = prefixes.iter().find_map(|p| rest.strip_prefix(p)) {
                found.extend(v.split(',').filter(|s| !s.is_empty()));
            }
        } else if taking {
            found.extend(arg.split(',').filter(|s| !s.is_empty()));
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
    let mut actions = Vec::new();
    for raw in goals {
        match (!raw.is_empty() && !raw.contains('=')).then(|| extract(raw)) {
            Some(goal) if goal == "clean" || is_check_goal(goal) => actions.push(goal.to_owned()),
            _ => return Err(Some(raw.to_owned())),
        }
    }
    if actions.iter().any(|g| g != "clean") {
        Ok(actions)
    } else {
        Err(actions.into_iter().next())
    }
}

fn cargo(arguments: &[String]) -> Kind {
    let (command, own, for_tests) = split_cargo(arguments);
    let mut names = targets(own, CARGO_VALUES).chain(targets(for_tests, CARGO_TEST_VALUES));
    let is_whole = !has(own, CARGO_PARTS);
    let (is_check, is_whole) = match command {
        "t" | "test" => (true, is_whole && names.next().is_none()),
        "b" | "build" => (true, is_whole && has(own, &["--release", "-r"])),
        "doc" => (!has(own, &["--open"]), false),
        "nextest" => match after_options(own, CARGO_VALUES) {
            [s, r @ ..] if s == "r" || s == "run" => {
                let mut f = targets(r, CARGO_VALUES).chain(targets(for_tests, CARGO_TEST_VALUES));
                (true, is_whole && f.next().is_none())
            }
            [s, ..] if s == "archive" || s == "list" => (true, false),
            _ => (false, false),
        },
        "xtask" => {
            let task = names.next();
            let tests_all = task == Some("test") && is_whole && names.next().is_none();
            (task.is_some_and(is_check_goal), tests_all)
        }
        "bench" => (true, true),
        "c" | "check" | "clippy" | "fmt" => (true, false),
        _ => (false, false),
    };
    judge(own, is_check && !is_endless(for_tests), is_whole)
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

fn split_cargo(args: &[String]) -> (&str, &[String], &[String]) {
    let skip = args.first().is_some_and(|a| a.starts_with('+'));
    let rest = args.get(usize::from(skip)..).unwrap_or_default();
    let [cmd, rest @ ..] = after_options(rest, CARGO_VALUES) else {
        return ("", &[], &[]);
    };
    // Cargo's own arguments end at "--". Behind it, a name picks some of the tests as well.
    let (mut halves, empty) = (rest.splitn(2, |a| a == "--"), &[][..]);
    (
        cmd,
        halves.next().unwrap_or(empty),
        halves.next().unwrap_or(empty),
    )
}

fn javascript(name: &str, args: &[String]) -> Option<Kind> {
    let sub = args.first().map_or("", String::as_str);
    let after = args.get(1..).unwrap_or_default();
    let tests =
        |s: &[String]| is_whole(s, TEST_VALUES) && !has(args, NARROWING) && !has(args, &["-o"]);
    let (is_check, is_whole) = match name {
        // Type checking a few named files is quick; a project is not.
        "tsc" => {
            let is_code = |t: &str| is_file(t) && Path::new(t).extension() != Some("json".as_ref());
            (true, !targets(args, TSC_VALUES).any(is_code))
        }
        "eslint" => {
            let broad = |t: &str| !is_file(t) && !t.contains('$');
            let whole = is_whole(args, ESLINT_VALUES) || targets(args, ESLINT_VALUES).any(broad);
            (true, whole && !has(args, &["--stdin"]))
        }
        "jest" => (true, tests(args)),
        "mocha" => (true, is_whole(args, MOCHA_VALUES)),
        "vitest" => match after_options(args, TEST_VALUES) {
            [s, ..] if matches!(s.as_str(), "dev" | "init" | "watch") => (false, false),
            [s, ..] if s == "list" => (true, false),
            [s, ..] if s == "bench" => (true, true),
            [s, rest @ ..] if matches!(s.as_str(), "related" | "run" | "typecheck") => {
                (true, tests(rest))
            }
            _ => (true, tests(args)),
        },
        // Somebody has to step through the test then.
        "playwright" => (sub == "test" && !has(args, &["--debug"]), tests(after)),
        "cypress" => (sub == "run", false),
        "next" | "storybook" | "vite" => (sub == "build", true),
        // The bundlers build unless told otherwise.
        "tsup" => (!has(args, &["--onSuccess"]), true),
        "webpack" => {
            let sub = after_options(args, WEBPACK_VALUES).first();
            (
                !sub.is_some_and(|s| WEBPACK_NON_BUILD.contains(&s.as_str())),
                true,
            )
        }
        "rollup" => (true, true),
        _ => return None,
    };
    let whole = is_whole && !has(args, &["-v"]);
    Some(judge(args, is_check, whole))
}

/// A package script says what it does in its name: `test`, `build:prod`, `lint`. One that is
/// named after something else first, as in `docs:build`, may be small.
pub(crate) fn package_script(manager: &str, name: &str, args: &[String]) -> Kind {
    let is_named_after_it = name == "type-check" || parts(name).next().is_some_and(names_a_check);
    let is_narrow = says(name, &["affected", "changed", "file", "related", "staged"]);
    let values = [package_options(manager), TEST_VALUES].concat();
    let whole = is_named_after_it && !is_narrow && is_whole(args, &values) && !has(args, &["-v"]);
    judge(args, is_check_goal(name), whole)
}

/// A script of the repository's own that says it checks something, as in `scripts/check.sh` or
/// `scripts/site.mjs build`.
pub(crate) fn own_script(path: &str, args: &[String]) -> Kind {
    let path = Path::new(path);
    let is_code = path.extension().is_some();
    let stem = path.file_stem().and_then(|n| n.to_str()).unwrap_or("");
    let ok = !says(stem, ENDLESS) && !says(stem, NOT_A_CHECK);
    let is_named_so = stem.split(['-', '.', '_']).any(names_a_check);
    let is_told_to = args.first().is_some_and(|w| is_check_goal(w));
    let is_file = is_code || path.components().count() > 1;
    let is_check = ok && (is_file && is_named_so || is_code && is_told_to);
    judge(args, is_check, false)
}

fn describe_own_script(raw: &str, fallback: &str, args: &[String]) -> String {
    let file = Path::new(raw)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(fallback);
    let is_named_so = file.split(['-', '.', '_']).any(names_a_check);
    let first = args.first().filter(|a| !is_named_so && is_check_goal(a));
    first
        .and_then(|a| goal_word(a))
        .map_or_else(|| file.to_owned(), |a| format!("{file} {a}"))
}

/// True when a single task or goal name says that it tests, builds or checks, and nothing else.
pub(crate) fn is_check_goal(goal: &str) -> bool {
    // `build:run` starts what it has built, while `test:run` is a test that ends.
    let starts = goal.rsplit(':').next() == Some("run") && !says(goal, TESTS);
    if !is_name(goal) || starts {
        return false;
    }
    // A test with `ui` behind it opens an interface, while `build:ui` and `ui:test` end.
    let mut from_test = parts(goal).skip_while(|p| !TESTS.contains(p));
    let says_so = parts(goal).any(names_a_check) || says(goal, STEPS);
    says_so && !from_test.any(|p| p == "ui") && !says(goal, ENDLESS) && !says(goal, NOT_A_CHECK)
}

/// True for a word that says that something is tested, built or checked.
fn names_a_check(word: &str) -> bool {
    TESTS.contains(&word) || CHECKS.contains(&word)
}

/// True for a word that can only name something. One with other signs can be code: `npx -c`, for
/// example, hands it to a shell.
pub(crate) fn is_name(word: &str) -> bool {
    let is_plain = |it: char| it.is_alphanumeric() || "%+-./:@_~".contains(it);
    !word.is_empty() && word.chars().all(is_plain)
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
    name.split([':', '-', '_', '/', '.'])
}

/// True when a short flag tells `name` to wait for changes.
fn watches(name: &str, args: &[String]) -> bool {
    let short = |ok: fn(char) -> bool, f| {
        args.iter().any(|a| {
            a.strip_prefix('-')
                .is_some_and(|s| s.contains(f) && s.chars().all(ok))
        })
    };
    // Jest takes workers at `-w`, and Gradle takes properties at `-P`; combined flags stay lowercase.
    WATCH_W.contains(&name) && short(|c| c.is_ascii_lowercase(), 'w')
        || matches!(name, "gradle" | "gradlew") && short(|c| "adhimqstuvwS".contains(c), 't')
}

/// True for a command that keeps running or waits for somebody.
pub(crate) fn is_endless(args: &[String]) -> bool {
    args.iter().enumerate().any(|(i, arg)| {
        let next = args.get(i + 1).map_or("", String::as_str);
        match arg.split_once('=').unwrap_or((arg, next)) {
            // Mocha has styles of tests there, and Turborepo styles of output.
            ("--ui", "bdd" | "exports" | "qunit" | "stream" | "tdd" | "tui") => false,
            (flag, value) if ENDLESS_FLAGS.contains(&flag) => value != "false",
            // With a value it is the number of workers, or a workspace.
            ("-w", value) => value.is_empty() || value.starts_with('-'),
            _ => false,
        }
    })
}

/// True when a run names no files, or so many that it hardly matters.
fn is_whole(args: &[String], values: &[&str]) -> bool {
    let is_part = |t: &&str| !SUITES.contains(&t.trim_start_matches("./").trim_end_matches('/'));
    match targets(args, values).filter(is_part).count() {
        0 => !has(args, NARROWING),
        named => named > MANY_FILES,
    }
}

/// Files, directories and filters: every argument that is neither an option nor its value, nor a
/// number.
fn targets<'a>(args: &'a [String], values: &[&str]) -> impl Iterator<Item = &'a str> {
    let mut is_value = false;
    args.iter().map(String::as_str).filter(move |arg| {
        let skipped = is_value || arg.starts_with('-') || is_number(arg);
        is_value = values.contains(arg);
        !skipped
    })
}

/// A number or a percentage.
fn is_number(word: &str) -> bool {
    word.trim_end_matches('%')
        .split('.')
        .all(|d| d.parse::<u64>().is_ok())
}

/// True when one of the options is present, alone or as `--option=value`.
pub(crate) fn has(args: &[String], options: &[&str]) -> bool {
    args.iter()
        .any(|a| options.contains(&a.split_once('=').map_or(a.as_str(), |(k, _)| k)))
}

/// A single file, not a directory or a pattern.
fn is_file(target: &str) -> bool {
    Path::new(target).extension().is_some() && !target.contains(['*', '?', '{'])
}

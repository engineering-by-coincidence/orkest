//! What makes a run of each known tool heavy, judged by its arguments.

use std::path::Path;

use crate::kind::Kind;

/// With more files than this, a run that names its files is as heavy as a whole one.
const MANY_FILES: usize = 10;

/// Programs that can be started by name through a package manager.
pub(crate) const TOOLS: &[&str] = &[
    "eslint", "jest", "next", "playwright", "rollup", "storybook", "tsc", "tsup", "vite", "vitest",
    "webpack",
];

/// Programs that only ever check, and quickly.
pub(crate) const QUICK_TOOLS: &[&str] = &["mypy", "oxlint", "prettier", "pyright", "ruff"];

/// Options that only ask for information.
const INFORMATION: &[&str] = &[
    "--collect-only", "--help", "--init", "--list", "--listTests", "--print-config",
    "--showConfig", "--version", "-V", "-h",
];
/// Options that narrow a test run to what changed or to a pattern.
const NARROWING: &[&str] = &[
    "--changed", "--changedSince", "--findRelatedTests", "--lastCommit", "--onlyChanged",
    "--testPathPattern", "--testPathPatterns", "-o",
];

/// Options followed by a value, which must not be taken for a file.
const TEST_VALUES: &[&str] = &[
    "--config", "--configLoader", "--coverageDirectory", "--environment", "--exclude",
    "--maxWorkers", "--mode", "--outputFile", "--pool", "--project", "--reporter", "--root",
    "--selectProjects", "--shard", "--testNamePattern", "--testPathIgnorePatterns",
    "--testTimeout", "-c", "-r", "-t", "-w",
];
const PLAYWRIGHT_VALUES: &[&str] = &[
    "--config", "--grep", "--project", "--reporter", "--retries", "--shard", "--workers", "-c",
    "-g", "-j",
];
const ESLINT_VALUES: &[&str] = &[
    "--cache-location", "--config", "--ext", "--format", "--global", "--ignore-pattern",
    "--max-warnings", "--output-file", "--parser", "--parser-options", "--plugin", "--rule",
    "--stdin-filename", "--suppressions-location", "-c", "-f", "-o",
];
const TSC_VALUES: &[&str] = &[
    "--jsx", "--lib", "--module", "--outDir", "--project", "--target", "-p",
];
const PYTEST_VALUES: &[&str] = &[
    "--durations", "--junitxml", "--maxfail", "--rootdir", "--tb", "-c", "-k", "-m", "-n", "-o",
    "-p",
];
const CARGO_VALUES: &[&str] = &[
    "--features", "--jobs", "--manifest-path", "--profile", "--target", "--target-dir", "-F", "-j",
];
/// Options that pick a part of a Cargo workspace.
const CARGO_PARTS: &[&str] = &[
    "--bin", "--doc", "--example", "--lib", "--package", "--test", "-p",
];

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

pub(crate) fn python(module: &str, arguments: &[String]) -> Kind {
    let is_whole = match module {
        "pytest" => is_whole(arguments, PYTEST_VALUES),
        "unittest" => {
            let discovers =
                arguments.is_empty() || arguments.iter().any(|argument| argument == "discover");
            discovers && !has(arguments, &["--pattern", "-k", "-p"])
        }
        _ => return Kind::Other,
    };
    judge(arguments, true, is_whole)
}

pub(crate) fn cargo(arguments: &[String]) -> Kind {
    let arguments = match arguments {
        [toolchain, rest @ ..] if toolchain.starts_with('+') => rest,
        all => all,
    };
    let Some((command, arguments)) = arguments.split_first() else {
        return Kind::Other;
    };
    let is_whole = !has(arguments, CARGO_PARTS);
    match command.as_str() {
        "t" | "test" => judge(
            arguments,
            true,
            is_whole && self::is_whole(arguments, CARGO_VALUES),
        ),
        "b" | "build" => judge(
            arguments,
            true,
            is_whole && has(arguments, &["--release", "-r"]),
        ),
        "bench" | "c" | "check" | "clippy" | "doc" | "fmt" | "nextest" | "xtask" => Kind::Light,
        _ => Kind::Other,
    }
}

pub(crate) fn tool(name: &str, arguments: &[String]) -> Kind {
    let subcommand = arguments.first().map_or("", String::as_str);
    let after = arguments.get(1..).unwrap_or_default();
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
        "vitest" => match subcommand {
            "dev" | "init" | "watch" => (false, false),
            "list" => (true, false),
            "bench" | "related" | "run" => (true, tests(after)),
            _ => (true, tests(arguments)),
        },
        "playwright" => (subcommand == "test", is_whole(after, PLAYWRIGHT_VALUES)),
        "next" | "storybook" | "vite" => (subcommand == "build", true),
        // The bundlers build unless told otherwise.
        _ => (subcommand != "serve", true),
    };
    // Jest takes a number of workers there. The others watch, whatever comes after it.
    let watches = name != "jest" && has(arguments, &["-w"]);
    judge(
        arguments,
        is_check && !watches,
        is_whole && !has(arguments, &["-v"]),
    )
}

fn tests(arguments: &[String]) -> bool {
    let narrowed =
        has(arguments, NARROWING) && targets(arguments, TEST_VALUES).count() <= MANY_FILES;
    !narrowed && is_whole(arguments, TEST_VALUES)
}

/// True for a command that keeps running.
fn is_endless(arguments: &[String]) -> bool {
    let mut arguments = arguments.iter().map(String::as_str).peekable();
    while let Some(argument) = arguments.next() {
        let watches = match argument {
            "--ui" | "--watch" | "--watchAll" => true,
            // With a value it is the number of workers, or a workspace.
            "-w" => arguments.peek().is_none_or(|next| next.starts_with('-')),
            _ => false,
        };
        if watches {
            return true;
        }
    }
    false
}

/// True when a run names no files, or so many that it hardly matters.
pub(crate) fn is_whole(arguments: &[String], values: &[&str]) -> bool {
    let named = targets(arguments, values)
        .filter(|target| !matches!(*target, "." | "./"))
        .count();
    named == 0 || named > MANY_FILES
}

/// Files, directories and filters: every argument that is neither an option nor its value.
fn targets<'words>(
    arguments: &'words [String],
    values: &[&str],
) -> impl Iterator<Item = &'words str> {
    let mut is_value = false;
    arguments
        .iter()
        .map(String::as_str)
        .filter(move |argument| {
            let skipped = is_value || argument.starts_with('-');
            is_value = !is_value && values.contains(argument);
            !skipped
        })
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

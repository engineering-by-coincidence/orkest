//! What makes a run of each known tool heavy, judged by its arguments.

use std::path::Path;

/// With more files than this, a run that names its files is as heavy as a whole one.
const MANY_FILES: usize = 10;

/// Programs that can be started by name through a package manager.
pub(crate) const TOOLS: &[&str] = &[
    "eslint", "jest", "next", "playwright", "rollup", "storybook", "tsc", "tsup", "vite", "vitest",
    "webpack",
];

/// Options that only ask for information.
pub(crate) const INFORMATION: &[&str] = &[
    "--help", "--init", "--list", "--listTests", "--print-config", "--showConfig", "--version",
    "-V", "-h", "-v",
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

pub(crate) fn python(module: &str, arguments: &[String]) -> bool {
    match module {
        "pytest" => {
            !has(arguments, &["--collect-only", "--help", "--version", "-h"])
                && is_whole(arguments, PYTEST_VALUES)
        }
        "unittest" => {
            let discovers =
                arguments.is_empty() || arguments.iter().any(|argument| argument == "discover");
            discovers && !has(arguments, &["--pattern", "-k", "-p"])
        }
        _ => false,
    }
}

pub(crate) fn cargo(arguments: &[String]) -> bool {
    let arguments = match arguments {
        [toolchain, rest @ ..] if toolchain.starts_with('+') => rest,
        all => all,
    };
    let Some((command, arguments)) = arguments.split_first() else {
        return false;
    };
    let whole = !has(arguments, CARGO_PARTS) && !has(arguments, &["--help", "--list", "-h"]);
    match command.as_str() {
        "t" | "test" => whole && is_whole(arguments, CARGO_VALUES),
        "b" | "build" => whole && has(arguments, &["--release", "-r"]),
        _ => false,
    }
}

pub(crate) fn tool(name: &str, arguments: &[String]) -> bool {
    let subcommand = arguments.first().map_or("", String::as_str);
    let after = arguments.get(1..).unwrap_or_default();
    match name {
        // Type checking a few named files is quick; a project is not.
        "tsc" => {
            let is_code = |target: &str| {
                is_file(target) && Path::new(target).extension() != Some("json".as_ref())
            };
            !is_endless(arguments) && !targets(arguments, TSC_VALUES).any(is_code)
        }
        "eslint" => {
            let broad = |target: &str| !is_file(target) && !target.contains('$');
            !has(arguments, &["--stdin"])
                && (is_whole(arguments, ESLINT_VALUES)
                    || targets(arguments, ESLINT_VALUES).any(broad))
        }
        "jest" => tests(arguments),
        "vitest" => match subcommand {
            "dev" | "init" | "list" | "watch" => false,
            "bench" | "related" | "run" => tests(after),
            _ => tests(arguments),
        },
        "playwright" => {
            subcommand == "test" && !is_endless(after) && is_whole(after, PLAYWRIGHT_VALUES)
        }
        "next" | "storybook" | "vite" => subcommand == "build" && !is_endless(after),
        // The bundlers build unless told otherwise.
        _ => subcommand != "serve" && !is_endless(arguments),
    }
}

fn tests(arguments: &[String]) -> bool {
    let narrowed =
        has(arguments, NARROWING) && targets(arguments, TEST_VALUES).count() <= MANY_FILES;
    !narrowed && !is_endless(arguments) && is_whole(arguments, TEST_VALUES)
}

/// True for a command that keeps running. Inside the gate it would never let anyone else in.
pub(crate) fn is_endless(arguments: &[String]) -> bool {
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

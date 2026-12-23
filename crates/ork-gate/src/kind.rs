//! What a command is to the gate, judged by its words.
//!
//! A command that is not recognised is not heavy. Missing one costs some speed, while refusing a
//! light one stops an agent for nothing.

use std::path::Path;

use crate::shell;
use crate::tools::{self, has, judge};

/// `sh -c "sh -c ..."` is followed this far.
const MAX_SCRIPTS: usize = 3;

/// Words of the shell that may stand before a command.
const KEYWORDS: &[&str] = &[
    "!", "do", "elif", "else", "if", "then", "until", "while", "{",
];
/// Programs that run the command behind them, and their options that are followed by a value.
const WRAPPERS: &[&str] = &[
    "caffeinate", "corepack", "env", "gtimeout", "nice", "nohup", "time", "timeout",
];
const WRAPPER_VALUES: &[&str] = &["-k", "-n", "-o", "-s", "-t", "-u"];
/// Those that do so behind the word `run` or `exec`.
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
    "--with-requirements", "-C", "-P", "-e", "-f", "-i", "-p", "-w",
];
const SHELLS: &[&str] = &["bash", "dash", "sh", "zsh"];

/// Options of an interpreter that are followed by a value, and those that hold code.
const INTERPRETER_VALUES: &[&str] = &[
    "--conditions", "--import", "--loader", "--require", "-C", "-W", "-X", "-r",
];
const CODE: &[&str] = &["--eval", "--print", "-c", "-e", "-p", "-pe"];

/// Options of a package manager that are followed by a value.
pub(crate) const PACKAGE_VALUES: &[&str] = &[
    "--cwd", "--dir", "--filter", "--loglevel", "--package", "--prefix", "--registry",
    "--workspace", "--workspace-concurrency", "-C", "-F", "-p", "-w",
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
    gated(words).map_or_else(|| judged(words), kind)
}

/// The first heavy command in a shell command line that is not behind the gate of the program with
/// the given name, as it was written.
pub fn heavy(line: &str, gate: &str) -> Option<String> {
    first_heavy(line, gate, MAX_SCRIPTS)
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
        (judged(words) == Kind::Heavy).then(|| command.source_after(in_front).to_owned())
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
        if !WRAPPERS.contains(&name) {
            break;
        }
        let rest = after_options(rest, WRAPPER_VALUES);
        let has_duration = name.ends_with("timeout");
        words = start(rest.get(usize::from(has_duration)..).unwrap_or_default());
    }
    words
}

fn is_assignment(word: &str) -> bool {
    let is_name = |name: &str| {
        name.chars()
            .all(|letter| letter.is_ascii_alphanumeric() || letter == '_')
    };
    word.split_once('=')
        .is_some_and(|(name, _)| !name.is_empty() && is_name(name))
}

/// The script in `sh -c script`.
fn script(words: &[String]) -> Option<&str> {
    let (shell, arguments) = words.split_first()?;
    let runs_a_script = |option: &String| {
        option
            .strip_prefix('-')
            .is_some_and(|letters| !letters.starts_with('-') && letters.ends_with('c'))
    };
    let position = arguments.iter().position(runs_a_script)?;
    let script = arguments.get(position + 1)?;
    SHELLS.contains(&program(shell)).then_some(script)
}

/// The name of a program without its directory, and without the extension of a JavaScript file.
fn program(word: &str) -> &str {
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

fn judged(words: &[String]) -> Kind {
    let Some((first, arguments)) = words.split_first() else {
        return Kind::Other;
    };
    let first = without_version(first);
    match program(first) {
        "bunx" | "npx" | "pnpx" => judged(after_options(arguments, PACKAGE_VALUES)),
        "bun" | "npm" | "pnpm" | "yarn" => package_manager(arguments),
        name if RUNNERS.contains(&name) => runner(arguments),
        name if name == "node" || name.starts_with("python") || SHELLS.contains(&name) => {
            interpreter(words, arguments)
        }
        name => tools::tool(name, arguments).unwrap_or_else(|| tools::own_script(first, arguments)),
    }
}

/// What `uv run` and its like start: a program, or a script that the project gave a name.
fn runner(arguments: &[String]) -> Kind {
    let command = match after_options(arguments, RUNNER_VALUES) {
        [word, rest @ ..] if word == "run" || word == "exec" => after_options(rest, RUNNER_VALUES),
        _ => return Kind::Other,
    };
    match judged(unwrapped(command)) {
        Kind::Other => {
            let task = command.first().map(String::as_str);
            judge(command, tools::is_told_to_check(task), false)
        }
        known => known,
    }
}

/// An interpreter with a script, a module or the test runner that is part of it.
fn interpreter(words: &[String], arguments: &[String]) -> Kind {
    let rest = after_options(arguments, INTERPRETER_VALUES);
    let options = arguments
        .get(..arguments.len() - rest.len())
        .unwrap_or_default();
    if script(words).is_some() || has(options, CODE) {
        Kind::Other
    } else if has(options, &["--test"]) {
        judge(arguments, true, false)
    } else {
        // A module has the name of its program, as in `python -m pytest`.
        judged(rest)
    }
}

fn package_manager(arguments: &[String]) -> Kind {
    let Some((first, rest)) = after_options(arguments, PACKAGE_VALUES).split_first() else {
        return Kind::Other;
    };
    match first.as_str() {
        // "yarn workspace NAME ..." names the package without a dash.
        "workspace" => package_manager(rest.get(1..).unwrap_or_default()),
        "foreach" => package_manager(after_options(rest, EACH_VALUES)),
        "run" | "run-script" | "workspaces" => package_manager(rest),
        "dlx" | "exec" | "x" => judged(after_options(rest, PACKAGE_VALUES)),
        "t" | "tst" => tools::package_script("test", rest),
        name => tools::tool(name, rest).unwrap_or_else(|| tools::package_script(name, rest)),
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
mod tests {
    use super::{Kind, kind};

    fn heavy(line: &str) -> Option<String> {
        super::heavy(line, "ork")
    }

    #[test]
    fn whole_runs_are_heavy() {
        for line in [
            "vitest",
            "vitest run --coverage",
            "./node_modules/.bin/vitest run",
            "vitest run .",
            "npx jest",
            "npx jest -t 'renders'",
            "node node_modules/jest/bin/jest.js",
            "yarn vitest run",
            "npx playwright test",
            "playwright test --project chromium",
            "pytest",
            "pytest -v",
            "python3 -m pytest -k name",
            "python3 -m unittest discover -s tests",
            "cargo test",
            "cargo +nightly test --workspace -- --nocapture",
            "cargo build --release",
            "cargo test -v",
            "jest -w 2",
            "vitest --watch=false",
            "python3.14 -m pytest",
            "tsc --noEmit",
            "tsc --build tsconfig.json",
            "yarn tsc -p tsconfig.json",
            "eslint .",
            "eslint src",
            "eslint 'src/**/*.ts'",
            "eslint",
            "vite build",
            "next build",
            "webpack",
            "npx storybook build",
        ] {
            assert!(heavy(line).is_some(), "{line}");
        }
    }

    #[test]
    fn package_scripts_are_judged_by_name() {
        for line in [
            "yarn test",
            "npm test",
            "npm run build",
            "yarn build:prod",
            "pnpm check",
            "corepack pnpm test",
            "yarn --cwd packages/web test",
            "yarn workspace @app/web test",
            "pnpm --filter @app/web run lint",
            "npm -w @app/web run build",
            "npm run typecheck",
            "npm run lint -- --fix",
            "npm run build -w @app/web",
        ] {
            assert!(heavy(line).is_some(), "{line}");
        }
        for line in [
            "yarn install",
            "yarn start",
            "yarn test:changed",
            "npm run build:watch",
            "npm run build -- -w",
            "npm test -- src/a.test.ts",
            "yarn workspace @app/web test src/a.test.ts",
            "yarn",
            "npm run",
        ] {
            assert_eq!(heavy(line), None, "{line}");
        }
    }

    #[test]
    fn a_run_that_names_its_files_is_not() {
        for line in [
            "vitest run src/a.test.ts",
            "vitest related src/a.ts",
            "vitest --changed",
            "jest src/a",
            "jest --findRelatedTests src/a.ts",
            "playwright test login.spec.ts",
            "pytest tests/test_a.py",
            "python3 -m unittest tests.test_a",
            "cargo test the_name",
            "cargo test -p one",
            "cargo build",
            "eslint src/a.ts src/b.tsx",
            "eslint locales/fr.json",
            "jest --testPathPatterns=name",
            "eslint --stdin --stdin-filename src/a.ts",
            "tsc --noEmit src/a.ts",
        ] {
            assert_eq!(heavy(line), None, "{line}");
        }
        let files = "src/a.ts ".repeat(11);
        assert!(heavy(&format!("eslint {files}")).is_some());
        assert!(heavy(&format!("vitest related {files}")).is_some());
    }

    #[test]
    fn files_that_only_the_shell_knows_are_taken_to_be_few() {
        for line in [
            "eslint $FILES",
            "eslint --fix $(git diff --name-only)",
            "eslint `cat list`",
            "vitest run $FILE",
        ] {
            assert_eq!(heavy(line), None, "{line}");
        }
    }

    #[test]
    fn commands_that_never_end_or_only_inform_are_not() {
        for line in [
            "vite", "next dev", "vitest --watch", "vitest watch", "tsc --watch", "webpack serve",
            "vitest --version", "jest --listTests", "playwright test --list", "playwright install",
            "cargo test --help", "command -v vitest", "tsc --showConfig", "tsc -v",
            "tsc -w -p tsconfig.json", "tsc -w src/a.ts", "rollup -w config.js",
        ] {
            assert_eq!(heavy(line), None, "{line}");
        }
    }

    #[test]
    fn the_command_is_found_inside_a_longer_line() {
        for (line, found) in [
            (
                "cd pkg && CI=1 yarn test > log 2>&1; echo done",
                "yarn test",
            ),
            ("bash -lc 'vitest run | tail'", "vitest run"),
            (
                "CI=1 time -p nice -n 5 timeout -k 5 600 npx vitest run",
                "nice -n 5 timeout -k 5 600 npx vitest run",
            ),
            ("corepack pnpm test", "corepack pnpm test"),
            ("if yarn lint; then echo ok; fi", "yarn lint"),
            ("out=\"$(tsc --noEmit)\"", "tsc --noEmit"),
            (
                "CI=1 npx jest -t 'shows a name' 2>&1",
                "npx jest -t 'shows a name'",
            ),
            ("eslint \"$ROOT\"/a.ts .", "eslint \"$ROOT\"/a.ts ."),
            ("ork gate -- yarn test && yarn build", "yarn build"),
        ] {
            assert_eq!(heavy(line).as_deref(), Some(found), "{line}");
        }
    }

    #[test]
    fn the_gate_of_another_ork_does_not_count() {
        let line = "cd web && ork gate --heavy -- yarn test";
        assert_eq!(super::heavy(line, "ork2").as_deref(), Some("yarn test"));
        let line = "timeout 60 ork gate -- timeout 50 yarn test";
        assert_eq!(
            super::heavy(line, "ork2").as_deref(),
            Some("timeout 50 yarn test")
        );
        assert_eq!(super::heavy("ork2 gate -- yarn test", "ork2"), None);
        assert_eq!(
            super::heavy("ork gate -- vitest run a.test.ts", "ork2"),
            None
        );
    }

    #[test]
    fn a_command_that_is_only_mentioned_is_not_heavy() {
        for line in [
            "ork gate -- yarn test",
            "grep -r vitest .",
            "cat jest.config.js",
            "echo hi # yarn build",
            "echo 'yarn build'",
            "git commit -F - <<'END'\nyarn build\nEND",
            "echo \"unclosed\nyarn test",
            "which tsc",
            "node tools/test.js",
            "",
        ] {
            assert_eq!(heavy(line), None, "{line}");
        }
    }

    fn kind_of(line: &str) -> Kind {
        let words: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        kind(&words)
    }

    #[test]
    fn smaller_checks_are_light() {
        for line in [
            "vitest run src/a.test.ts",
            "yarn eslint src/a.ts",
            "vitest list",
            "oxlint .",
            "npx prettier --check .",
            "yarn docs:build",
            "yarn test:changed",
            "npm run lint -- src/a.ts",
            "cargo clippy --workspace",
            "cargo xtask test",
            "python3 -m unittest tests.test_a",
            "node --test",
            "node --test tests/a.test.mjs",
            "node scripts/build.mjs --production",
            "node scripts/site.mjs typecheck",
            "bash scripts/check.sh",
            "./scripts/run-e2e.sh",
            "env CI=1 ./check",
            "ork gate -- ./check",
        ] {
            assert_eq!(kind_of(line), Kind::Light, "{line}");
        }
        assert_eq!(kind_of("time npx vitest run"), Kind::Heavy);
    }

    #[test]
    fn what_is_no_check_or_never_ends_is_something_else() {
        for line in [
            "git push", "rm -rf build", "sh -c vitest", "bash -lc ./check.sh", "node -e test()",
            "python3 -c test", "node server.js", "node", "test -e file", "/bin/rm build",
            "scripts/check.sh --watch", "tsc -w src/a.ts", "yarn", "yarn install", "yarn dev:test",
            "yarn test --watch", "vitest --watch", "vite", "playwright install", "cargo run",
            "cargo install ripgrep", "ork gate -- git push", "",
        ] {
            assert_eq!(kind_of(line), Kind::Other, "{line}");
        }
    }
}

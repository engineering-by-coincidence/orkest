//! Which commands are heavy: whole test suites, production builds and project-wide checks.
//!
//! A command that is not recognised is not heavy. Missing one costs some speed, while refusing a
//! light one stops an agent for nothing.

use std::path::Path;

use crate::shell;
use crate::tools::{self, INFORMATION, TOOLS, has, is_endless, is_whole};

/// `sh -c "sh -c ..."` is followed this far.
const MAX_SCRIPTS: usize = 3;

/// Words that may stand before a command without changing what it is.
const KEYWORDS: &[&str] = &[
    "!", "do", "elif", "else", "if", "then", "until", "while", "{",
];
const WRAPPERS: &[&str] = &[
    "caffeinate", "command", "corepack", "env", "exec", "gtimeout", "nice", "nohup", "time",
    "timeout",
];
const SHELLS: &[&str] = &["bash", "dash", "sh", "zsh"];

/// Options of a package manager that are followed by a value.
const PACKAGE_VALUES: &[&str] = &[
    "--cwd", "--dir", "--filter", "--prefix", "--workspace", "-C", "-F", "-w",
];

/// The first heavy command in a shell command line, as it was written, or nothing when there is none.
pub fn heavy(line: &str) -> Option<String> {
    first_heavy(line, MAX_SCRIPTS)
}

fn first_heavy(line: &str, scripts: usize) -> Option<String> {
    shell::commands(line).iter().find_map(|command| {
        let words = unwrapped(&command.words);
        if let Some(script) = script(words) {
            return first_heavy(script, scripts.checked_sub(1)?);
        }
        let in_front = command.words.len() - words.len();
        is_heavy(words).then(|| command.source_after(in_front).to_owned())
    })
}

/// The command without assignments, keywords and wrappers such as `time` in front of it.
fn unwrapped(mut words: &[String]) -> &[String] {
    while let [first, rest @ ..] = words {
        let name = program(first);
        if name == "command" && has(rest, &["-V", "-v"]) {
            return &[]; // It looks a command up without running it.
        }
        words = if is_assignment(first) || KEYWORDS.contains(&name) {
            rest
        } else if WRAPPERS.contains(&name) {
            let rest = after_options(rest, &["-k", "-n", "-s", "-u"]);
            let has_duration = name.ends_with("timeout");
            rest.get(usize::from(has_duration)..).unwrap_or_default()
        } else {
            return words;
        };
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

fn is_heavy(words: &[String]) -> bool {
    let Some((first, arguments)) = words.split_first() else {
        return false;
    };
    match program(first) {
        "bunx" | "npx" | "pnpx" => is_heavy(after_options(arguments, PACKAGE_VALUES)),
        "bun" | "npm" | "pnpm" | "yarn" => package_manager(arguments),
        "node" => is_heavy(arguments),
        name if name.starts_with("python") => match arguments {
            [flag, module, arguments @ ..] if flag == "-m" => tools::python(module, arguments),
            _ => false,
        },
        "pytest" => tools::python("pytest", arguments),
        "cargo" => tools::cargo(arguments),
        name => {
            TOOLS.contains(&name) && !has(arguments, INFORMATION) && tools::tool(name, arguments)
        }
    }
}

fn package_manager(arguments: &[String]) -> bool {
    let arguments = after_options(arguments, PACKAGE_VALUES);
    let Some((first, rest)) = arguments.split_first() else {
        return false;
    };
    match first.as_str() {
        // "yarn workspace NAME ..." names the package without a dash.
        "workspace" => rest.get(1..).is_some_and(package_manager),
        "dlx" | "exec" | "x" => is_heavy(after_options(rest, PACKAGE_VALUES)),
        "run" | "run-script" => after_options(rest, PACKAGE_VALUES)
            .split_first()
            .is_some_and(|(name, rest)| script_is_heavy(name, rest)),
        name if TOOLS.contains(&name) => is_heavy(arguments),
        name => script_is_heavy(name, rest),
    }
}

/// A package script says what it does in its name: `test`, `build:prod`, `lint`.
fn script_is_heavy(name: &str, arguments: &[String]) -> bool {
    let mut parts = name.split([':', '-', '_']);
    let checks = matches!(
        parts.next(),
        Some(
            "build"
                | "check"
                | "e2e"
                | "eslint"
                | "lint"
                | "test"
                | "tests"
                | "tsc"
                | "typecheck"
                | "types"
        )
    ) || name == "type-check";
    let narrow = parts.any(|part| {
        matches!(
            part,
            "affected" | "changed" | "dev" | "file" | "related" | "staged" | "watch"
        )
    });
    checks
        && !narrow
        && !has(arguments, INFORMATION)
        && !is_endless(arguments)
        && is_whole(arguments, PACKAGE_VALUES)
}

/// The arguments after any options in front, given those that take a value.
fn after_options<'words>(mut arguments: &'words [String], values: &[&str]) -> &'words [String] {
    while let [option, rest @ ..] = arguments {
        if !option.starts_with('-') {
            break;
        }
        let taken = usize::from(values.contains(&option.as_str()));
        arguments = rest.get(taken..).unwrap_or_default();
    }
    arguments
}

#[cfg(test)]
mod tests {
    use super::heavy;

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
            "tsc -w -p tsconfig.json",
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
                "time nice -n 5 timeout 600 npx vitest run",
                "npx vitest run",
            ),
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
}

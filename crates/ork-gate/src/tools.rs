//! What makes a run of each known tool heavy, judged by its arguments, and what a script or a task
//! says by its name.

mod options;

use std::path::Path;

use crate::kind::{Kind, PACKAGE_VALUES, after_options};
use options::{
    CARGO_PARTS, CARGO_TEST_VALUES, CARGO_VALUES, ESLINT_VALUES, INFORMATION, MOCHA_VALUES,
    NARROWING, PYTEST_VALUES, TEST_VALUES, TSC_VALUES,
};

/// With more files than this, a run that names its files is as heavy as a whole one.
const MANY_FILES: usize = 10;

/// Programs that only ever check, whatever they are told.
const CHECKERS: &[&str] = &[
    "mypy", "nox", "oxlint", "prettier", "pyright", "rspec", "ruff", "tox", "vue-tsc",
];
/// Build tools that ork judges by the names of their tasks, and no further.
const BUILD_TOOLS: &[&str] = &[
    "bazel", "deno", "dotnet", "go", "gradle", "gradlew", "just", "lerna", "make", "mvn", "mvnw",
    "nx", "swift", "turbo", "xcodebuild",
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
const STEPS: &[&str] = &["assemble", "compile", "package", "verify", "vet"];
/// Words behind the name of a test that say what is done with it instead.
const NO_TEST: &[&str] = &["codegen", "debug", "install", "open", "report", "ui"];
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
    // A package manager keeps this one for itself, as in `npm run webpack -- serve`.
    let arguments = match arguments {
        [separator, rest @ ..] if separator == "--" => rest,
        all => all,
    };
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
        name if BUILD_TOOLS.contains(&name) => {
            // Gradle leaves out the task behind `-x`.
            let tasks = targets(arguments, &["-x"]);
            judge(arguments, is_told_to_check(tasks), false)
        }
        name => return javascript(name, arguments),
    };
    Some(kind)
}

fn cargo(arguments: &[String]) -> Kind {
    let arguments = match arguments {
        [toolchain, rest @ ..] if toolchain.starts_with('+') => rest,
        all => all,
    };
    let (command, arguments) = match after_options(arguments, CARGO_VALUES) {
        [nextest, run, rest @ ..] if nextest == "nextest" && run == "run" => ("test", rest),
        [command, rest @ ..] => (command.as_str(), rest),
        [] => return Kind::Other,
    };
    // Cargo's own arguments end at "--". Behind it, a name picks some of the tests as well.
    let mut halves = arguments.splitn(2, |argument| argument == "--");
    let own = halves.next().unwrap_or_default();
    let for_tests = halves.next().unwrap_or_default();
    let mut names = targets(own, CARGO_VALUES).chain(targets(for_tests, CARGO_TEST_VALUES));
    let is_whole = !has(own, CARGO_PARTS);
    let (is_check, is_whole) = match command {
        "t" | "test" => (true, is_whole && names.next().is_none()),
        "b" | "build" => (true, is_whole && has(own, &["--release", "-r"])),
        "xtask" => {
            let task = names.next();
            let tests_all = task == Some("test") && is_whole && names.next().is_none();
            (is_told_to_check(task), tests_all)
        }
        "bench" | "c" | "check" | "clippy" | "doc" | "fmt" | "nextest" => (true, false),
        _ => (false, false),
    };
    judge(arguments, is_check, is_whole)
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
pub(crate) fn package_script(name: &str, arguments: &[String]) -> Kind {
    // A test with one of these behind it waits for somebody or does not test, while `build:ui` does
    // build and ends.
    let mut test = parts(name).skip_while(|part| !TESTS.contains(part));
    let tests_nothing = test.any(|part| NO_TEST.contains(&part));
    let is_check = parts(name).any(names_a_check) && !says(name, ENDLESS) && !tests_nothing;
    let is_named_after_it = name == "type-check" || parts(name).next().is_some_and(names_a_check);
    let is_narrow = says(name, &["affected", "changed", "file", "related", "staged"]);
    let values = [PACKAGE_VALUES, TEST_VALUES].concat();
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

/// True when a task says that it tests, builds or checks, and none that it serves, runs or deploys
/// something.
pub(crate) fn is_told_to_check<'words>(tasks: impl IntoIterator<Item = &'words str>) -> bool {
    let mut is_check = false;
    for task in tasks {
        let says_so = parts(task).any(names_a_check) || says(task, STEPS);
        // `make build run` starts the program, unlike `turbo run build` and `run-tests`.
        let runs = is_check && !says_so && says(task, &["run"]);
        if runs || says(task, ENDLESS) || says(task, &["deploy", "publish", "push"]) {
            return false;
        }
        is_check |= says_so;
    }
    is_check
}

/// True for a word that says that something is tested, built or checked.
fn names_a_check(word: &str) -> bool {
    TESTS.contains(&word) || CHECKS.contains(&word)
}

/// True when a part of a name is one of the words.
fn says(name: &str, words: &[&str]) -> bool {
    parts(name).any(|part| words.contains(&part))
}

fn parts(name: &str) -> impl Iterator<Item = &str> {
    name.split([':', '-', '_'])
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

#[cfg(test)]
mod tests {
    use crate::kind::{Kind, kind};
    use crate::shell::commands;

    fn assert_kind(expected: Kind, lines: &[&str]) {
        for line in lines {
            assert_eq!(kind(&commands(line)[0].words), expected, "{line}");
        }
    }

    fn heavy(lines: &[&str]) {
        assert_kind(Kind::Heavy, lines);
    }

    fn light(lines: &[&str]) {
        assert_kind(Kind::Light, lines);
    }

    fn other(lines: &[&str]) {
        assert_kind(Kind::Other, lines);
    }

    #[test]
    fn programs_that_only_run_another_one_are_looked_through() {
        heavy(&[
            "uv run pytest", "uv run python -m pytest", "uv run -m pytest",
            "uv run --with x pytest", "uv run --python 3.12 pytest", "uv run -p 3.12 pytest",
            "uv --project a run pytest", "poetry run pytest", "pipenv run pytest",
            "hatch -e a run pytest", "coverage run -m pytest", "coverage run -m unittest",
        ]);
        heavy(&[
            "coverage run -p --source app -m pytest",
            "python3 -m coverage run -m pytest",
        ]);
        light(&[
            "uv run pytest tests/a.py", "uv run make test", "bundle exec rspec", "hatch run test",
            "pipenv run lint",
        ]);
        other(&[
            "uv add pytest", "uv run serve.py", "hatch run docs:serve", "coverage report", "uv run",
        ]);
    }

    #[test]
    fn a_package_is_known_by_its_name_whatever_its_version() {
        heavy(&[
            "npx vitest@latest run", "bunx vitest@4 run", "pnpm dlx vitest@4 run",
            "yarn dlx vitest@4.1 run", "npm exec jest@30", "npx @scope/vitest@1 run",
            "npx -p typescript tsc", "npx --package a@1 tsc -b", "npm exec vitest@4 -- run",
        ]);
        light(&[
            "npx eslint@9 src/a.ts", "npx @scope/build-web@1.2", "npx lib/@a/b.js test",
        ]);
        other(&["npx vite@7", "npx tool@1.2 build"]);
    }

    #[test]
    fn a_package_script_is_found_however_it_is_run() {
        heavy(&[
            "npm t", "npm tst", "yarn workspaces run test", "yarn run jest",
            "npm run vitest -- run", "npm --loglevel error test",
        ]);
        heavy(&[
            "yarn workspaces foreach -A run test",
            "yarn workspaces foreach -Ap --include 'web-*' run build",
        ]);
        light(&["npm t -- src/a.test.ts", "yarn workspaces run docs:build"]);
        other(&[
            "yarn workspaces focus", "yarn workspaces list", "npm run webpack -- serve",
        ]);
    }

    #[test]
    fn a_build_tool_is_judged_by_its_task() {
        light(&[
            "make test", "make -j 4 build", "just check", "./gradlew test", "gradle :app:test",
            "gradle clean assemble", "mvn clean package", "./mvnw verify", "go test ./...",
            "go build ./...", "go vet ./...", "swift test", "dotnet test", "deno task lint",
            "bazel test //...", "npx turbo run build", "yarn turbo test:unit",
            "npx nx run-many -t test", "nx test ui", "nx run tools:test", "npx lerna run build",
            "xcodebuild test", "tox", "nox", "npx vue-tsc --noEmit", "npx cypress run",
            "turbo run build --ui stream", "make build run-tests", "gradle build -x test",
            "mvn compile",
        ]);
        other(&[
            "make", "make deploy", "just deploy test", "nx run test-app:deploy", "mvn deploy",
            "gradle --build-cache run", "go run .", "go get x", "nx serve test-app",
            "turbo run dev", "turbo run build:watch", "gradle test --continuous",
            "npx cypress open", "docker build .",
        ]);
        other(&[
            "make build serve", "make build run", "make test deploy-site", "gradle build publish",
            "mvn compile quarkus:dev", "mvn package spring-boot:run", "nx run web:serve:test",
            "turbo run start:test", "gradle bootRun -x test", "make build docker-push",
        ]);
    }

    #[test]
    fn cargo_is_judged_by_its_subcommand() {
        heavy(&[
            "cargo nextest run", "cargo nextest run -P ci", "cargo -q test", "cargo --locked test",
            "cargo --color never test", "cargo -q build --release", "cargo test --exclude a",
            "cargo test --color always", "cargo t -- --test-threads 1", "cargo test -- --skip a",
            "cargo xtask test", "cargo xtask test --verbose",
        ]);
        light(&[
            "cargo nextest run -p a", "cargo nextest run -E a", "cargo nextest run a",
            "cargo nextest list", "cargo test tests", "cargo test -- --exact a",
            "cargo xtask check --full", "cargo xtask build-docs", "cargo xtask test a",
            "cargo xtask test -p a", "cargo xtask test -- a", "cargo xtask test-one",
        ]);
        light(&["cargo nextest run --filterset=a"]);
        other(&[
            "cargo xtask", "cargo xtask deploy", "cargo xtask release test", "cargo -q run",
        ]);
    }

    #[test]
    fn one_of_the_usual_directories_is_no_single_file() {
        heavy(&[
            "pytest tests/", "pytest ./tests -v", "python3 -m pytest tests", "pytest src",
            "pytest ./", "vitest run src", "jest __tests__", "playwright test e2e/", "mocha spec",
            "npm test -- src", "yarn test ./test/",
        ]);
        light(&[
            "pytest tests/unit/api", "vitest run src/button", "jest button", "mocha test/a.js",
            "npm test -- src/button",
        ]);
    }

    #[test]
    fn the_value_of_an_option_is_no_file() {
        heavy(&[
            "vitest run --bail 1", "vitest run --retry 2", "jest --bail 1",
            "npm test -- --load 50%", "npm test -- --maxWorkers 2", "yarn test --reporter verbose",
            "npm test -- -t 'a name'", "npm test --prefix a", "pytest --timeout 60",
            "pytest --cov app", "pytest --cov -k name", "pytest --log-format a",
            "jest --modulePaths a", "mocha --ui tdd", "mocha -u tdd", "mocha --file a.js",
            "playwright test --timeout 99", "tsc --outFile dist/a.js", "tsc --jsxFactory a.b",
        ]);
        light(&[
            "jest --bail src/a.test.ts", "eslint a.ts --concurrency 2",
            "eslint --env browser a.ts", "eslint a.ts --rulesdir rules",
            "eslint --ignore-path b a.ts", "mocha -c test/a.js", "mocha -p test/a.js",
        ]);
        light(&[
            "eslint a.ts --cache-strategy content",
            "eslint a.ts --report-unused-disable-directives-severity error",
            "eslint a.ts --report-unused-inline-configs error",
            "eslint a.ts --resolve-plugins-relative-to b",
        ]);
    }

    #[test]
    fn a_narrowed_run_is_light() {
        light(&[
            "pytest --lf", "pytest --last-failed -x", "jest --onlyFailures", "jest -o",
            "npm t -- --testPathPattern=a", "yarn test --changed", "npm test -- --onlyChanged",
            "yarn test --lastCommit", "npm test -- --include a.ts", "pytest --co -q",
            "pytest --fixtures", "pytest --markers", "jest --clearCache",
        ]);
        light(&[
            "playwright test --last-failed",
            "playwright test --only-changed=main",
        ]);
        heavy(&[
            "pytest --ff", "pytest -o a=b", "npm test -- -o", "eslint . -o a.txt",
        ]);
    }

    #[test]
    fn what_keeps_running_is_something_else() {
        other(&[
            "webpack watch", "webpack w", "webpack s", "rollup -cw", "tsc -bw", "mocha -w",
            "vitest --watch=true", "jest --watchAll=true", "playwright test --debug",
            "playwright test --ui", "npm run test:ui", "npm run test:debug", "yarn e2e:open",
            "yarn web:test:ui", "yarn build:serve", "yarn start:test",
        ]);
        heavy(&[
            "jest --watch=false", "npm run test:server", "npm run build:ui", "tsc -allowJs",
        ]);
        light(&["yarn ui:test"]);
    }
}

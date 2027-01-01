use super::{Kind, commands, kind};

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
        "npm run vitest:ci",
        "yarn jest:ci",
        "pnpm mocha:ci",
        "npm run playwright",
        "npm run playwright -- --headed",
        "npm run pytest",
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
        "npm run playwright -- a.spec.ts",
        "npm run playwright -- install",
        "npm run playwright -- --ui",
        "npm run playwright:install",
        "npm run playwright:report",
        "npm run vitest:ui",
        "npm run jest:watch",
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

#[test]
fn each_command_is_read_without_what_only_wraps_it() {
    let line = "cd web && CI=1 timeout 5 git fetch; sh -c 'git status && env A=1 ls -a'";
    let read: Vec<String> = commands(line).iter().map(|it| it.words.join(" ")).collect();
    assert_eq!(read, ["cd web", "git fetch", "git status", "ls -a"]);
}

#[test]
fn each_command_says_which_shell_runs_it() {
    let line = "a && (b; (c)) && (d) && e `f` $(g) && sh -c 'h; (i)' && sh -c 'j' && k";
    let found = commands(line);
    let shell = |name: &str| {
        let command = found
            .iter()
            .find(|it| it.words.first().is_some_and(|it| it == name));
        command.map_or_default(|it| it.shell.clone())
    };
    for name in ["a", "e", "k"] {
        assert!(shell(name).is_empty(), "{name}");
    }
    assert!(shell("c").len() == 2 && shell("c").starts_with(&shell("b")));
    assert!(shell("i").len() == 2 && shell("i").starts_with(&shell("h")));
    let mut own = ["b", "d", "f", "g", "h", "j"].map(shell).to_vec();
    assert!(own.iter().all(|it| it.len() == 1), "{own:?}");
    own.sort();
    own.dedup();
    assert_eq!(own.len(), 6);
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
        "cargo xtask check",
        "python3 -m unittest tests.test_a",
        "python3 -Werror -m unittest tests.test_a",
        "python3 -Xdev scripts/check.py",
        "node --test",
        "node --test tests/a.test.mjs",
        "node scripts/build.mjs --production",
        "node scripts/site.mjs typecheck",
        "bash scripts/check.sh",
        "bash -ex scripts/check.sh",
        "./scripts/run-e2e.sh",
        "./scripts/pytest.sh",
        "python3 scripts/run_jest.py",
        "env CI=1 ./check",
        "ork gate -- ./check",
    ] {
        assert_eq!(kind_of(line), Kind::Light, "{line}");
    }
    assert_eq!(kind_of("time npx vitest run"), Kind::Heavy);
}

/// Whoever lets an agent use the gate has not let it run a program that it writes right there.
#[test]
fn code_in_the_command_is_not_let_in() {
    for line in [
        "python3 -c'code' pytest",
        "python3 -Ic code test.py",
        "python3 -uc code pytest",
        "python3 - tests/test_a.py",
        "python3 -i tests/test_a.py",
        "node -e'code' vitest",
        "node -pe code test.js",
        "node --eval=code vitest",
        "node - test.js",
        "node --interactive test.js",
        "bash -ce code test.sh",
        "bash -c",
        "sh -s test.sh",
        "env -S code pytest",
        "env -S'-i code' vitest",
        "env -iS code pytest",
        "env -u CI -S code pytest",
        "env --split-string=code pytest",
        "env --split code pytest",
    ] {
        assert_eq!(kind_of(line), Kind::Other, "{line}");
    }
    assert_eq!(kind_of("env -u CI -i A=S pytest"), Kind::Heavy);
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

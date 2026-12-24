use ork_gate::{Kind, heavy as first_heavy, kind, summary, unexpected_task};

fn words(line: &str) -> Vec<String> {
    let (mut out, mut current, mut quoted) = (Vec::new(), String::new(), false);
    for ch in line.chars() {
        match ch {
            '\'' => quoted = !quoted,
            ' ' if !quoted => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(ch),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

fn assert_kind(expected: Kind, lines: &[&str]) {
    for line in lines {
        assert_eq!(kind(&words(line)), expected, "{line}");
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
        "uv run pytest",
        "uv run python -m pytest",
        "uv run -m pytest",
        "uv run --with x pytest",
        "uv run --python 3.12 pytest",
        "uv run -p 3.12 pytest",
        "uv --project a run pytest",
        "poetry run pytest",
        "pipenv run pytest",
        "hatch -e a run pytest",
        "coverage run -m pytest",
        "coverage run -m unittest",
        "coverage run -p --source app -m pytest",
        "python3 -m coverage run -m pytest",
    ]);
    light(&[
        "uv run pytest tests/a.py", "uv run make test", "bundle exec rspec", "hatch run test",
        "pipenv run lint",
    ]);
    other(&[
        "uv add pytest", "uv run serve.py", "hatch run docs:serve", "coverage report", "uv run",
        "uv run playwright install", "uv run vitest watch", "poetry run vitest --watch",
        "hatch run gradle -t test", "uv run cargo nextest self", "pipenv run ruff server",
        "uv run env A=1 vitest watch", "uv run tox", "poetry run nox",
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
        "npm t",
        "bun test",
        "npm run test:run",
        "bun --cwd web run -b test",
        "npm tst",
        "yarn workspaces run test",
        "yarn run jest",
        "npm run vitest -- run",
        "npm --loglevel error test",
        "yarn workspaces foreach -A run test",
        "yarn workspaces foreach -Ap --include 'web-*' run build",
    ]);
    light(&[
        "npm t -- src/a.test.ts",
        "yarn workspaces run docs:build",
        "npm run verify",
    ]);
    other(&[
        "yarn workspaces focus", "yarn workspaces list", "npm run webpack -- serve",
        "npm run deploy:test", "npm install-test", "npm clean-install-test", "yarn test:publish",
        "pnpm migrate:check", "npm run update:test", "yarn delete:test",
    ]);
}

#[test]
fn a_build_tool_is_judged_by_its_task() {
    light(&[
        "make test", "make -j 4 build", "make -j build", "gmake check", "./gradlew test",
        "gradle :app:test", "gradle :deploy-svc:test", "gradle clean assemble",
        "mvn clean package", "./mvnw verify", "npx turbo run build", "yarn turbo test:unit",
        "npx nx run-many -t test", "nx run-many -t test lint", "nx test ui", "nx run tools:test",
        "npx lerna run build", "npx vue-tsc --noEmit", "npx cypress run",
        "turbo run build --ui stream", "make build run-tests", "gradle build -x test",
        "mvn compile", "prettier --write .", "prettier -w .", "ruff check --fix",
        "ruff check server", "ruff format .", "oxlint --fix .", "eslint --fix src/a.ts",
    ]);
    other(&[
        "make", "make clean", "make deploy", "nx run test-app:deploy", "nx run test-app:migrate",
        "mvn deploy", "gradle --build-cache run", "nx serve test-app", "turbo run dev",
        "turbo run build:watch", "gradle test --continuous", "npx cypress open", "docker build .",
        "tox", "nox", "tox exec -- rm -rf build",
    ]);
}

#[test]
fn multi_goal_runners_accept_only_when_every_goal_is_a_check() {
    light(&[
        "make -s test",
        "make -f Makefile test",
        "make -C pkg clean test",
        "mvn -P ci -pl core -s settings.xml clean verify",
        "./gradlew --no-daemon -p app test",
        "npx turbo run --filter web build test",
        "npx nx run-many -t test,lint",
        "nx affected --targets test, lint --projects web api",
        "nx run-many -t=test,lint",
        "npx lerna --scope web run build,test",
    ]);
    other(&[
        "make -s deploy test",
        "make --unknown-opt val test",
        "gradle -s deploy test",
        "nx run-many -t test deploy",
        "nx affected --target build ship",
        "nx run-many --targets test,lint publish --parallel",
        "make test install",
        "make install test",
        "make SHELL=/bin/sh test",
        "mvn clean install",
        "mvn test site-deploy",
        "gradle test installDist",
        "gradle :test-svc:bootRun",
        "npx turbo run test deploy",
        "npx nx run-many -t test,deploy",
        "npx lerna run build,publish",
        "make build serve",
        "make build run",
        "make test deploy-site",
        "gradle build publish",
        "mvn compile quarkus:dev",
        "mvn package spring-boot:run",
        "nx run web:serve:test",
        "turbo run start:test",
        "gradle bootRun -x test",
        "make build docker-push",
        "turbo run --color deploy test",
        "turbo run --remote-only deploy test",
        "turbo run --framework-inference deploy test",
        "turbo run --env-mode deploy test",
        "nx --parallel deploy test",
        "mvn --color deploy test",
        "caffeinate -s rm pytest",
        "pnpm -w deploy test",
        "bun -p deploy test",
        "bun -p 'require(\"./test/deploy.js\")'",
        "bun -e 'test()'",
        "npx jest --watch-all",
        "gradlew test --debug-jvm",
        "uv run --upgrade pytest",
        "uv run -U pytest",
        "npm run build -- --publish always",
        "npm run build:run",
        "npx -c 'deploy; ./bin/vitest'",
        "npm exec -c 'deploy; ./bin/vitest'",
        "pnpm -c exec 'deploy; ./bin/vitest'",
        "yarn exec 'deploy; ./bin/vitest'",
        "bun x -p a 'deploy; ./bin/vitest'",
        "yarn 'deploy;x-test'",
        "hatch run 'deploy;x-test'",
        "make 'deploy;x-test'",
        "npx -c 'deploy ./bin/vitest'",
        "bun run --print 'test()'",
        "npm -p deploy test",
        "uv -w evil run pytest",
    ]);
}

#[test]
fn runner_options_that_evaluate_edit_or_upload_are_refused() {
    other(&[
        "make --eval='all:' test", "make -E 'all:' test", "gradle test --scan",
    ]);
}

#[test]
fn rejected_goals_are_named_for_error_reporting() {
    for (line, rejected) in [
        ("make -s deploy test", "deploy"),
        ("make --unknown-opt val test", "val"),
        ("make test install", "install"),
        ("mvn clean test install", "install"),
        ("./gradlew check publish", "publish"),
        ("gradle :test-app:bootRun", ":test-app:bootRun"),
        ("npx turbo run build deploy", "deploy"),
        ("npx nx run-many -t test,ship", "ship"),
        ("nx run-many -t test deploy", "deploy"),
        (
            "nx affected --targets test,lint publish --parallel",
            "publish",
        ),
        ("nx run test-app:migrate", "test-app:migrate"),
        ("npx lerna run test,publish", "publish"),
        ("uv run make test install", "install"),
        ("turbo run --color deploy test", "deploy"),
    ] {
        assert_eq!(
            unexpected_task(&words(line)).as_deref(),
            Some(rejected),
            "{line}"
        );
    }
}

#[test]
fn summaries_keep_only_the_tool_and_its_action() {
    for (line, expected) in [
        (
            "SECRET=xyz yarn --registry https://u:p@h/ test src/a.test.ts",
            "yarn test",
        ),
        ("npm -w @secret/pkg run build -- --mode prod", "npm build"),
        ("pnpm -w run test:my-credential", "pnpm test"),
        ("uv run my-credential-test", "uv test"),
        (
            "RUSTFLAGS='-C opt=3' cargo +nightly build --release --features x",
            "cargo build",
        ),
        ("cargo t -- --nocapture secret_name", "cargo test"),
        ("cargo xtask check --full", "cargo xtask check"),
        (
            "API_KEY=1 npx vitest@4 run src/secret.test.ts -t token",
            "vitest run",
        ),
        ("TOKEN=1 python3 -m pytest tests/secret.py -k key", "pytest"),
        (
            "uv --extra-index-url https://u:p@h run pytest -k key",
            "pytest",
        ),
        ("./gradlew :secret-app:test -Ptoken=abc", "gradlew test"),
        ("mvn -s /secret/settings.xml clean package", "mvn package"),
        ("mvn -s /secret/settings.xml package", "mvn package"),
        ("make -C /secret/dir -j 4 test check", "make test"),
        ("turbo run --token my-test-value build", "turbo test"),
        ("turbo run web#build:secret-prod", "turbo build"),
        (
            "cargo xtask --token my-test-value check",
            "cargo xtask test",
        ),
        ("cargo --unknown secret-cmd test", "cargo"),
        ("/bin/sh scripts/check.sh --token secret", "check.sh"),
        (
            "node scripts/site.mjs typecheck --token secret",
            "site.mjs typecheck",
        ),
    ] {
        assert_eq!(summary(&words(line)), expected, "{line}");
    }
}

#[test]
fn cargo_is_judged_by_its_subcommand() {
    heavy(&[
        "cargo nextest run", "cargo nextest run -P ci", "cargo nextest r",
        "cargo nextest --color auto r", "cargo -q test", "cargo --locked test",
        "cargo --color never test", "cargo -q build --release", "cargo test --exclude a",
        "cargo test --color always", "cargo t -- --test-threads 1", "cargo test -- --skip a",
        "cargo xtask test", "cargo xtask test --verbose",
    ]);
    light(&[
        "cargo nextest run -p a",
        "cargo nextest r -p a",
        "cargo nextest run -E a",
        "cargo nextest run a",
        "cargo nextest r a",
        "cargo nextest list",
        "cargo nextest archive",
        "cargo doc",
        "cargo fmt",
        "cargo test tests",
        "cargo test -- --exact a",
        "cargo xtask check --full",
        "cargo xtask build-docs",
        "cargo xtask test a",
        "cargo xtask test -p a",
        "cargo xtask test -- a",
        "cargo xtask test-one",
        "cargo nextest run --filterset=a",
    ]);
    other(&[
        "cargo xtask", "cargo xtask deploy", "cargo xtask release test", "cargo -q run",
        "cargo nextest", "cargo nextest self update", "cargo nextest self setup",
        "cargo nextest show-config", "cargo doc --open",
    ]);
}

#[test]
fn one_of_the_usual_directories_is_no_single_file() {
    heavy(&[
        "pytest tests/", "pytest ./tests -v", "python3 -m pytest tests", "pytest src", "pytest ./",
        "vitest run src", "jest __tests__", "playwright test e2e/", "mocha spec",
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
        "vitest run --bail 1", "vitest run --retry 2", "jest --bail 1", "npm test -- --load 50%",
        "npm test -- --maxWorkers 2", "yarn test --reporter verbose", "npm test -- -t 'a name'",
        "npm test --prefix a", "pytest --timeout 60", "pytest --cov app", "pytest --cov -k name",
        "pytest --log-format a", "jest --modulePaths a", "mocha --ui tdd", "mocha -u tdd",
        "mocha --file a.js", "playwright test --timeout 99", "tsc --outFile dist/a.js",
        "tsc --jsxFactory a.b",
    ]);
    light(&[
        "jest --bail src/a.test.ts",
        "eslint a.ts --concurrency 2",
        "eslint --env browser a.ts",
        "eslint a.ts --rulesdir rules",
        "eslint --ignore-path b a.ts",
        "mocha -c test/a.js",
        "mocha -p test/a.js",
        "eslint a.ts --cache-strategy content",
        "eslint a.ts --report-unused-disable-directives-severity error",
        "eslint a.ts --report-unused-inline-configs error",
        "eslint a.ts --resolve-plugins-relative-to b",
        "vitest run --browser src/a.test.ts",
        "vitest run --coverage.changed src/a.test.ts",
    ]);
}

#[test]
fn a_narrowed_run_is_light() {
    light(&[
        "pytest --lf",
        "pytest --last-failed -x",
        "jest --onlyFailures",
        "jest -o",
        "npm t -- --testPathPattern=a",
        "yarn test --changed",
        "npm test -- --onlyChanged",
        "yarn test --lastCommit",
        "npm test -- --include a.ts",
        "pytest --co -q",
        "pytest --fixtures",
        "pytest --markers",
        "jest --clearCache",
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
        "webpack watch", "webpack w", "webpack s", "webpack -c a.js serve",
        "webpack -c a.js watch", "webpack init", "webpack -dw", "rollup -cw", "tsc -bw",
        "tsc --init", "mocha -w", "mocha -bw test/a.js", "vitest --watch=true",
        "vitest -w src/a.test.ts", "vitest -c a.ts watch", "vitest -c a.ts dev", "vitest --api",
        "vitest --standalone", "vitest --inspect-brk", "vite build -w", "storybook build -w",
        "tsup -w", "tsup --onSuccess 'node a.js'", "jest --watchAll=true", "jest --init",
        "eslint --mcp", "eslint --init", "oxlint --lsp", "oxlint --init", "mypy --install-types",
        "mypy --pdb", "ruff server", "ruff --config a.toml server", "ruff check -w src",
        "pyright -w src", "vue-tsc -w src/a.vue", "vue-tsc -bw", "nx test -w ui", "gradle -t test",
        "gradlew -qt check", "pytest -f", "pytest -f tests", "pytest --looponfail", "pytest --pdb",
        "pytest --trace", "pytest --pastebin=all", "cypress run --no-exit",
        "playwright test --debug", "playwright --debug test", "playwright test --ui",
        "playwright test --ui-port 9", "bun --watch test", "bun --hot test", "node --watch --test",
        "node --watch-path a --test", "node --watch a/check.mjs", "npm run test:ui",
        "npm run test:debug", "yarn e2e:open", "yarn web:test:ui", "yarn build:serve",
        "yarn start:test", "npm run build:preview",
    ]);
    heavy(&[
        "jest --watch=false", "npm run test:server", "npm run build:ui", "tsc -allowJs",
        "pytest -rf", "pytest -r f",
    ]);
    light(&["yarn ui:test", "gradle -w test", "make -w test"]);
    for refused in [
        "npm run deploy:test", "npm install-test", "uv run playwright install",
        "uv run vitest watch", "tox", "nox", "cargo nextest self update", "eslint --mcp",
        "eslint --init", "tsc --init", "jest --init", "pytest -f", "pytest --pdb",
        "webpack -c a.js serve", "bun --watch test",
    ] {
        assert_eq!(first_heavy(refused, "ork"), None, "{refused}");
    }
}

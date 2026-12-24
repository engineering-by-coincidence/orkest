//! The options of the known tools.
//!
//! The lists of values name options that are followed by one, which must not be taken for a file.
//! Those that pick what runs, such as `--testMatch`, are left out.

/// Options that only ask for information, or clean up.
pub(crate) const INFORMATION: &[&str] = &[
    "--clearCache", "--co", "--collect-only", "--fixtures", "--help", "--list", "--listTests",
    "--markers", "--print-config", "--showConfig", "--version", "-V", "-h",
];
/// Options that narrow a test run to what changed, what failed or a pattern.
pub(crate) const NARROWING: &[&str] = &[
    "--changed", "--changedSince", "--findRelatedTests", "--last-failed", "--lastCommit", "--lf",
    "--only-changed", "--onlyChanged", "--onlyFailures", "--testPathPattern", "--testPathPatterns",
];

/// Long flags that make a tool keep running, open an interface or wait for a debugger.
pub(crate) const ENDLESS_FLAGS: &[&str] = &[
    "--api", "--continuous", "--debug-jvm", "--hot", "--inspect-brk", "--inspect-wait",
    "--looponfail", "--lsp", "--mcp", "--no-exit", "--pdb", "--standalone", "--ui", "--ui-host",
    "--ui-port", "--watch", "--watch-all", "--watch-hmr", "--watch-path", "--watchAll",
];
/// Those with which a build or a test does more than that.
pub(crate) const MORE_FLAGS: &[&str] = &[
    "--deploy", "--init", "--install", "--publish", "--push", "--upload",
];
/// Tools where `-w` waits for changes, even with a target behind it.
pub(crate) const WATCH_W: &[&str] = &[
    "mocha", "nx", "pyright", "rollup", "ruff", "storybook", "tsc", "tsup", "vite", "vitest",
    "vue-tsc", "webpack",
];
pub(crate) const WEBPACK_VALUES: &[&str] = &[
    "--config", "--config-name", "--env", "--mode", "--name", "--node-env", "--output-path",
    "--stats", "--target", "-c", "-d", "-o",
];
pub(crate) const WEBPACK_NON_BUILD: &[&str] = &[
    "c", "create", "init", "l", "loader", "n", "new", "p", "plugin", "s", "serve", "server", "w",
    "watch",
];

/// For the test runners of JavaScript. A package script may be any of them.
pub(crate) const TEST_VALUES: &[&str] = &[
    "--add-reporter", "--attachmentsDir", "--browser.name", "--browser.provider",
    "--browser.trace", "--cacheDirectory", "--collectCoverageFrom", "--config", "--configLoader",
    "--coverage.exclude", "--coverage.htmlDir", "--coverage.include", "--coverage.provider",
    "--coverage.reporter", "--coverage.reportsDirectory", "--coverageDirectory",
    "--coveragePathIgnorePatterns", "--coverageProvider", "--coverageReporters",
    "--coverageThreshold", "--diff", "--env", "--environment", "--exclude", "--execArgv",
    "--extension", "--fgrep", "--fsModuleCachePath", "--global", "--globalSetup",
    "--globalTeardown", "--grep", "--grep-invert", "--haste", "--ignore", "--ignoreProjects",
    "--import", "--last-failed-file", "--loader", "--maxWorkers", "--mode", "--moduleDirectories",
    "--moduleFileExtensions", "--moduleNameMapper", "--modulePathIgnorePatterns", "--modulePaths",
    "--node-option", "--notifyMode", "--output", "--outputFile", "--pool", "--preset",
    "--prettierPath", "--project", "--projects", "--reporter", "--reporter-option",
    "--reporter-options", "--reporters", "--require", "--resolver", "--retries", "--root",
    "--rootDir", "--run-agents", "--runner", "--selectProjects", "--sequence.hooks",
    "--sequence.setupFiles", "--setupFiles", "--setupFilesAfterEnv", "--shard",
    "--snapshotSerializers", "--tagsFilter", "--test-list-invert", "--testEnvironment",
    "--testEnvironmentOptions", "--testNamePattern", "--testPathIgnorePatterns",
    "--testResultsProcessor", "--testRunner", "--testSequencer", "--testTimeout", "--timeout",
    "--trace", "--transform", "--transformIgnorePatterns", "--tsconfig", "--typecheck.checker",
    "--typecheck.tsconfig", "--ui", "--unmockedModulePathPatterns", "--update-source-method",
    "--vmMemoryLimit", "--workerIdleMemoryLimit", "--workers", "-G", "-O", "-R", "-c", "-g", "-j",
    "-n", "-p", "-r", "-t", "-w",
];
/// For Mocha itself, where `-c` and `-p` are flags.
pub(crate) const MOCHA_VALUES: &[&str] = &[
    "--config", "--exclude", "--extension", "--fgrep", "--file", "--global", "--globals", "--grep",
    "--ignore", "--import", "--loader", "--node-option", "--package", "--reporter",
    "--reporter-option", "--reporter-options", "--require", "--slow", "--timeout", "--ui", "-O",
    "-R", "-f", "-g", "-n", "-r", "-s", "-t", "-u",
];
pub(crate) const ESLINT_VALUES: &[&str] = &[
    "--cache-location",
    "--cache-strategy",
    "--concurrency",
    "--config",
    "--env",
    "--ext",
    "--fix-type",
    "--flag",
    "--format",
    "--global",
    "--ignore-path",
    "--ignore-pattern",
    "--max-warnings",
    "--output-file",
    "--parser",
    "--parser-options",
    "--plugin",
    "--report-unused-disable-directives-severity",
    "--report-unused-inline-configs",
    "--resolve-plugins-relative-to",
    "--rule",
    "--rulesdir",
    "--stdin-filename",
    "--suppress-rule",
    "--suppressions-location",
    "-c",
    "-f",
    "-o",
];
pub(crate) const TSC_VALUES: &[&str] = &[
    "--baseUrl", "--declarationDir", "--generateCpuProfile", "--generateTrace", "--jsx",
    "--jsxFactory", "--jsxFragmentFactory", "--lib", "--mapRoot", "--module", "--moduleResolution",
    "--moduleSuffixes", "--outDir", "--outFile", "--project", "--rootDir", "--sourceRoot",
    "--target", "--tsBuildInfoFile", "--typeRoots", "--types", "-m", "-p", "-t",
];
pub(crate) const PYTEST_VALUES: &[&str] = &[
    "--alluredir", "--assert", "--asyncio-mode", "--base-url", "--basetemp", "--browser",
    "--capture", "--code-highlight", "--color", "--confcutdir", "--config-file", "--cov",
    "--cov-config", "--cov-context", "--cov-report", "--deselect", "--dist", "--doctest-glob",
    "--doctest-report", "--ds", "--durations", "--html", "--ignore", "--ignore-glob",
    "--import-mode", "--junit-prefix", "--junit-xml", "--junitxml", "--last-failed-no-failures",
    "--lfnf", "--log-auto-indent", "--log-cli-date-format", "--log-cli-format", "--log-cli-level",
    "--log-date-format", "--log-disable", "--log-file", "--log-file-date-format",
    "--log-file-format", "--log-file-level", "--log-format", "--log-level", "--maxfail",
    "--numprocesses", "--override-ini", "--pastebin", "--pdbcls", "--pythonwarnings", "--rootdir",
    "--show-capture", "--tb", "--timeout-method", "-W", "-c", "-k", "-m", "-n", "-o", "-p", "-r",
];
/// With those of nextest.
pub(crate) const CARGO_VALUES: &[&str] = &[
    "--archive-file", "--cargo-profile", "--color", "--config", "--config-file", "--exclude",
    "--failure-output", "--features", "--final-status-level", "--jobs", "--lockfile-path",
    "--manifest-path", "--message-format", "--no-tests", "--partition", "--profile",
    "--run-ignored", "--status-level", "--success-output", "--target", "--target-dir",
    "--tool-config-file", "-C", "-F", "-P", "-Z", "-j", "-m",
];
/// Those of the tests themselves, behind `--`.
pub(crate) const CARGO_TEST_VALUES: &[&str] = &[
    "--color", "--format", "--logfile", "--shuffle-seed", "--skip", "--test-threads", "-Z",
];
/// Options that pick a part of a Cargo workspace or of its tests.
pub(crate) const CARGO_PARTS: &[&str] = &[
    "--bin", "--doc", "--example", "--filter-expr", "--filterset", "--lib", "--package", "--test",
    "-E", "-p",
];
/// Options of each build or task runner that take a separate argument value.
pub(crate) fn runner_options(name: &str) -> &'static [&'static str] {
    match name {
        "gmake" | "make" => &[
            "--assume-new", "--assume-old", "--directory", "--file", "--include-dir", "--makefile",
            "--new-file", "--old-file", "--what-if", "-C", "-I", "-W", "-f", "-o",
        ],
        "gradle" | "gradlew" => &[
            "--console", "--exclude-task", "--gradle-user-home", "--init-script", "--max-workers",
            "--priority", "--project-cache-dir", "--project-dir", "--project-prop",
            "--system-prop", "--warning-mode", "-I", "-g", "-p", "-x",
        ],
        "mvn" | "mvnw" => &[
            "--activate-profiles", "--file", "--global-settings", "--global-toolchains",
            "--log-file", "--projects", "--resume-from", "--settings", "--threads", "--toolchains",
            "-P", "-T", "-f", "-gs", "-gt", "-l", "-pl", "-rf", "-s", "-t",
        ],
        "nx" => &[
            "--configuration", "--exclude", "--output-style", "--projects", "--runner", "--target",
            "--targets", "-c", "-p", "-t",
        ],
        "turbo" => &[
            "--cache", "--cache-dir", "--concurrency", "--cwd", "--filter", "--global-deps",
            "--log-order", "--log-prefix", "--output-logs", "--ui", "-F",
        ],
        "lerna" => &[
            "--concurrency", "--ignore", "--loglevel", "--max-buffer", "--npm-client", "--scope",
        ],
        _ => &[],
    }
}

/// Options of a runner whose separate value is optional and numeric (as in `make -j 4 test`).
pub(crate) fn runner_numeric_options(name: &str) -> &'static [&'static str] {
    match name {
        "gmake" | "make" => &["-j", "-l"],
        _ => &[],
    }
}

/// Options of a package manager that are followed by a value. For each of them `-p` and `-w` mean
/// something else, which often takes none.
pub(crate) fn package_options(manager: &str) -> &'static [&'static str] {
    match manager {
        "npm" => &[
            "--loglevel", "--package", "--prefix", "--registry", "--workspace", "-C", "-w",
        ],
        "npx" => &[
            "--loglevel", "--package", "--prefix", "--registry", "--workspace", "-C", "-p", "-w",
        ],
        "pnpm" | "pnpx" => &[
            "--dir", "--filter", "--loglevel", "--package", "--registry",
            "--workspace-concurrency", "-C", "-F",
        ],
        "bun" => &["--cwd", "--filter", "--registry", "-F"],
        "bunx" => &["--package", "-p"],
        _ => &["--cwd", "--package", "--registry", "-p"],
    }
}

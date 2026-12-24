//! The options of the known tools.
//!
//! The lists of values name options that are followed by one, which must not be taken for a file.
//! Those that pick what runs, such as `--testMatch`, are left out.

/// Options that only ask for information, or clean up.
pub(crate) const INFORMATION: &[&str] = &[
    "--clearCache", "--co", "--collect-only", "--fixtures", "--help", "--init", "--list",
    "--listTests", "--markers", "--print-config", "--showConfig", "--version", "-V", "-h",
];
/// Options that narrow a test run to what changed, what failed or a pattern.
pub(crate) const NARROWING: &[&str] = &[
    "--changed", "--changedSince", "--findRelatedTests", "--last-failed", "--lastCommit", "--lf",
    "--only-changed", "--onlyChanged", "--onlyFailures", "--testPathPattern", "--testPathPatterns",
];

/// For the test runners of JavaScript. A package script may be any of them.
pub(crate) const TEST_VALUES: &[&str] = &[
    "--add-reporter", "--attachmentsDir", "--browser", "--browser.name", "--browser.provider",
    "--browser.trace", "--cacheDirectory", "--collectCoverageFrom", "--config", "--configLoader",
    "--coverage.changed", "--coverage.exclude", "--coverage.htmlDir", "--coverage.include",
    "--coverage.provider", "--coverage.reporter", "--coverage.reportsDirectory",
    "--coverageDirectory", "--coveragePathIgnorePatterns", "--coverageProvider",
    "--coverageReporters", "--coverageThreshold", "--diff", "--env", "--environment", "--exclude",
    "--execArgv", "--extension", "--fgrep", "--fsModuleCachePath", "--global", "--globalSetup",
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
    "--cache-file",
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
/// Options of build and task runners that take a separate argument value.
pub(crate) const TASK_VALUES: &[&str] = &[
    "--activate-profiles", "--color", "--concurrency", "--config", "--configuration", "--console",
    "--cwd", "--derivedDataPath", "--destination", "--dir", "--directory", "--exclude",
    "--exclude-task", "--filter", "--global-settings", "--gradle-user-home", "--include-dir",
    "--log-file", "--loglevel", "--max-workers", "--output", "--output-mode", "--output-sync",
    "--prefix", "--priority", "--profile", "--project", "--project-dir", "--projects",
    "--reporter", "--resultBundlePath", "--resume-from", "--scheme", "--scope", "--sdk",
    "--settings", "--threads", "--ui", "--warning-mode", "--working-directory", "--workspace",
    "-C", "-I", "-O", "-P", "-T", "-arch", "-configuration", "-d", "-derivedDataPath",
    "-destination", "-g", "-gs", "-o", "-p", "-pl", "-project", "-resultBundlePath", "-rf", "-s",
    "-scheme", "-sdk", "-workspace", "-x", "-xcconfig",
];
/// Options of build tools whose value is optional and numeric, as in `make -j 4 build`.
pub(crate) const NUMERIC_TASK_VALUES: &[&str] = &["--jobs", "--load-average", "-j", "-l"];

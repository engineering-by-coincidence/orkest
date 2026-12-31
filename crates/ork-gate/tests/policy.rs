//! Classification for admission is stricter than recognition by the hook.

use ork_gate::{Kind, Policy, Sample, kind};

#[test]
fn only_narrow_tests_can_join() {
    for (expected, lines) in [
        (
            Policy::Focused,
            &[
                "cargo test -p ork --test cli -- gate::scheduling",
                "cargo test -p ork my_filter",
                "cargo test -p ork --test cli -- hook:: --test-threads=2",
                "pytest -q tests/test_a.py::test_one",
                "pytest tests/test_a.py::test_one",
                "python3 -m pytest tests/test_a.py::test_one",
                "vitest run src/foo.test.ts",
                "node_modules/.bin/vitest run --project unit a.test.ts b.spec.ts",
            ][..],
        ),
        (
            Policy::Primary,
            &[
                "node --test tests/math.test.mjs",
                "node --test src/a.test.js",
                "node --test a.test.cjs",
                "cargo test",
                "cargo test -p ork --test cli",
                "cargo check",
                "cargo build --release --locked -p ork",
                "cargo test --workspace my_filter",
                "tsc -p tsconfig.json",
                "pytest",
                "vitest run",
                "vitest run a.test.ts b.test.ts c.test.ts d.test.ts e.test.ts f.test.ts",
            ][..],
        ),
        (
            Policy::Exclusive,
            &[
                "node --test",
                "node --test --watch a.test.js",
                "node --test ../a.test.mjs",
                "node --test *.test.js",
                "node --test browser.test.js",
                "node --test a.mjs",
                "cargo bench",
                "cargo test perf_budget",
                "cargo test timing_test",
                "cargo test browser_tests",
                "cargo test --manifest-path ../Cargo.toml my_filter",
                "cargo test --target-dir shared my_filter",
                "cargo test --config=other my_filter",
                "cargo test -- --skip slow",
                "cargo xtask test",
                "npm run check:timing",
                "/bin/sh check.sh",
                "pnpm run lint",
                "vitest run tests/",
                "vitest run --project e2e a.test.ts",
                "pytest ../test_a.py::test_one",
                "CARGO_TARGET_DIR=../other cargo test my_filter",
            ][..],
        ),
    ] {
        for line in lines {
            let words: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
            assert_eq!(Policy::for_command(&words), expected, "{line}");
            if expected == Policy::Focused {
                assert_eq!(kind(&words), Kind::Light, "{line}");
            }
        }
    }
}

#[test]
fn all_three_limits_must_be_met() {
    let minimum = Sample {
        processors: 4,
        busy_percent: 50,
        available_mib: 4096,
    };
    assert_eq!(minimum.pressure(), None);
    assert_eq!(
        Sample {
            processors: 3,
            ..minimum
        }
        .pressure(),
        Some("fewer than 4 processors")
    );
    assert_eq!(
        Sample {
            busy_percent: 51,
            ..minimum
        }
        .pressure(),
        Some("CPU busy")
    );
    assert_eq!(
        Sample {
            available_mib: 4095,
            ..minimum
        }
        .pressure(),
        Some("low memory")
    );
}

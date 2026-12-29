//! Eligibility to share is deliberately narrower than permission to run.

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    Exclusive,
    Primary,
    Focused,
}

impl Policy {
    pub fn for_command(words: &[String]) -> Self {
        let [tool, args @ ..] = words else {
            return Self::Exclusive;
        };
        if args.iter().any(|arg| sensitive(arg)) {
            return Self::Exclusive;
        }
        let policy = match (tool.as_str(), args) {
            ("cargo", [verb, rest @ ..]) => cargo(verb, rest),
            ("pytest", args) => pytest(args),
            ("python" | "python3", [m, p, args @ ..]) if m == "-m" && p == "pytest" => pytest(args),
            (
                "vitest" | "node_modules/.bin/vitest" | "./node_modules/.bin/vitest",
                [run, rest @ ..],
            ) if run == "run" => vitest(rest),
            ("tsc" | "node_modules/.bin/tsc" | "./node_modules/.bin/tsc", [p, config])
                if p == "-p"
                    && local(config)
                    && Path::new(config)
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("json")) =>
            {
                Self::Primary
            }
            _ => Self::Exclusive,
        };
        if policy == Self::Focused && crate::kind(words) != crate::Kind::Light {
            Self::Primary
        } else {
            policy
        }
    }
}

fn pytest(args: &[String]) -> Policy {
    let args = match args {
        [quiet, rest @ ..] if quiet == "-q" => rest,
        _ => args,
    };
    match args {
        [] => Policy::Primary,
        [case] if local(case) && case.contains(".py::test_") => Policy::Focused,
        _ => Policy::Exclusive,
    }
}

fn vitest(args: &[String]) -> Policy {
    let files = match args {
        [p, unit, rest @ ..] if p == "--project" && unit == "unit" => rest,
        _ => args,
    };
    if files.is_empty() {
        return Policy::Primary;
    }
    let test = |file: &String| local(file) && (file.contains(".test.") || file.contains(".spec."));
    if files.len() <= 5 && files.iter().all(test) {
        Policy::Focused
    } else {
        Policy::Exclusive
    }
}

fn sensitive(arg: &str) -> bool {
    let word = arg.to_ascii_lowercase();
    [
        "bench", "timing", "perf", "browser", "playwright", "visual", "e2e", "gpu", "integration",
    ]
    .iter()
    .any(|part| word.contains(part))
}

fn local(arg: &str) -> bool {
    !arg.starts_with(['-', '/']) && !arg.contains("..") && !arg.contains(['*', '?', '='])
}

fn cargo(verb: &str, mut args: &[String]) -> Policy {
    if !matches!(verb, "build" | "test" | "check" | "clippy") {
        return Policy::Exclusive;
    }
    let mut filter = false;
    let mut full = false;
    while let [arg, rest @ ..] = args {
        args = match (arg.as_str(), rest) {
            ("--package" | "-p" | "--test" | "--bin" | "--features" | "-F", [value, tail @ ..])
                if local(value) =>
            {
                tail
            }
            (
                "--lib" | "--locked" | "--offline" | "--quiet" | "-q" | "--nocapture" | "--exact"
                | "--test-threads=1" | "--test-threads=2" | "--",
                _,
            ) => rest,
            ("--workspace" | "--all-targets" | "--all-features" | "--release" | "-r", _) => {
                full = true;
                rest
            }
            (_, _)
                if verb == "test"
                    && !filter
                    && local(arg)
                    && arg.len() >= 3
                    && !arg.contains('/') =>
            {
                filter = true;
                rest
            }
            _ => return Policy::Exclusive,
        };
    }
    if filter && !full {
        Policy::Focused
    } else {
        Policy::Primary
    }
}

pub(crate) fn conflict(a: &Path, b: &Path, worktree: fn(&Path) -> PathBuf) -> Option<&'static str> {
    if !a.is_absolute() || !b.is_absolute() {
        return Some("unknown checkout");
    }
    let (left, right) = (worktree(a), worktree(b));
    if overlaps(&left, &right) {
        return Some("same checkout");
    }
    let (Some(first), Some(second)) = (resources(a, &left), resources(b, &right)) else {
        return Some("unknown resources");
    };
    first
        .iter()
        .any(|x| second.iter().any(|y| overlaps(x, y)))
        .then_some("shared directory")
}

fn overlaps(left: &Path, right: &Path) -> bool {
    left.starts_with(right) || right.starts_with(left)
}

fn resources(directory: &Path, root: &Path) -> Option<Vec<PathBuf>> {
    let mut paths = vec![root.to_path_buf()];
    if !directory.starts_with(root) || !directory.is_dir() {
        return None;
    }
    for path in directory.ancestors().take_while(|p| p.starts_with(root)) {
        for name in ["target", ".venv", "node_modules", "dist", ".pytest_cache"] {
            let resource = path.join(name);
            match fs::symlink_metadata(&resource) {
                Ok(_) => paths.push(resource.canonicalize().ok()?),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return None,
            }
        }
    }
    Some(paths)
}

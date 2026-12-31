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
    if !files.iter().all(test) {
        Policy::Exclusive
    } else if files.len() <= 5 {
        Policy::Focused
    } else {
        Policy::Primary
    }
}

pub(super) fn sensitive(arg: &str) -> bool {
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
        for name in [
            "target", ".venv", "node_modules", "dist", ".pytest_cache", "public", ".wrangler",
        ] {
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

impl Policy {
    /// Resolve package aliases in the checkout where the command will actually run.
    pub fn in_directory(words: &[String], directory: Option<&Path>) -> Self {
        let [tool, args @ ..] = words else {
            return Self::Exclusive;
        };
        if let ("node", [flag, file], Some(dir)) = (tool.as_str(), args, directory)
            && flag == "--test"
            && !sensitive(file)
            && local(file)
            && file
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"./_-".contains(&b))
            && [".test.js", ".test.mjs", ".test.cjs"]
                .iter()
                .any(|suffix| file.ends_with(suffix))
            && let Ok(path) = dir.join(file).canonicalize()
            && path == dir.join(file)
            && path.is_file()
        {
            return Self::Primary;
        }
        if tool == "npx" && args.first().is_some_and(|bin| bin == "vitest") {
            return match directory {
                Some(dir) if dir.join("node_modules/.bin/vitest").is_file() => {
                    Self::for_command(args)
                }
                _ => Self::Exclusive,
            };
        }
        if !matches!(tool.as_str(), "pnpm" | "npm") {
            return Self::for_command(words);
        }
        if let [exec, tail @ ..] = args
            && tool == "pnpm"
            && exec == "exec"
            && tail
                .first()
                .is_some_and(|bin| matches!(bin.as_str(), "vitest" | "tsc"))
        {
            return Self::for_command(tail);
        }
        let name = match args {
            [run, name] if run == "run" => name,
            [name] if tool == "pnpm" || name == "test" => name,
            _ => return Self::Exclusive,
        };
        if !matches!(
            name.as_str(),
            "lint" | "typecheck" | "build" | "check" | "test"
        ) {
            return Self::Exclusive;
        }
        directory
            .and_then(|dir| package_policy(dir, name))
            .unwrap_or(Self::Exclusive)
    }
}

fn package_policy(dir: &Path, name: &str) -> Option<Policy> {
    let path = dir.join("package.json");
    let metadata = fs::symlink_metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > 1024 * 1024 {
        return None;
    }
    let manifest: serde_json::Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let scripts = manifest.get("scripts")?.as_object()?;
    let mut budget = 32;
    let policy = script_policy(scripts, name, &mut budget)?;
    match (name, policy) {
        ("lint" | "typecheck", Policy::Focused) => Some(Policy::Focused),
        ("build" | "check" | "test", _) => Some(Policy::Primary),
        _ => None,
    }
}

type Scripts = serde_json::Map<String, serde_json::Value>;

/// Only static, non-fixing commands qualify as focused. An alias
/// inherits the heaviest step, including lifecycle scripts. Bound cycles and fan-out.
fn script_policy(scripts: &Scripts, name: &str, budget: &mut u8) -> Option<Policy> {
    *budget = budget.checked_sub(1)?;
    let mut policy = Policy::Focused;
    let body = scripts.get(name)?.as_str()?;
    for script in [
        scripts.get(&format!("pre{name}")),
        scripts.get(&format!("post{name}")),
    ]
    .into_iter()
    .flatten()
    {
        if steps(scripts, script.as_str()?, budget)? == Policy::Primary {
            policy = Policy::Primary;
        }
    }
    let main = steps(scripts, body, budget)?;
    Some(if main == Policy::Primary {
        main
    } else {
        policy
    })
}

fn steps(scripts: &Scripts, body: &str, budget: &mut u8) -> Option<Policy> {
    let mut policy = Policy::Focused;
    for step in body.split("&&") {
        let words: Vec<_> = step.split_ascii_whitespace().collect();
        let next = match words.as_slice() {
            ["tsc", "--noEmit"]
            | ["biome", "check", "."]
            | ["oxlint"]
            | ["oxlint", "--deny-warnings"]
            | ["eslint", "."] => Policy::Focused,
            ["tsc", "-p" | "--project", config]
                if local(config)
                    && Path::new(config)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
                    && config
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b)) =>
            {
                Policy::Focused
            }
            ["pnpm" | "npm", "run", name]
                if name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b":-_".contains(&b)) =>
            {
                script_policy(scripts, name, budget)?
            }
            ["pnpm" | "npm", "test"] => script_policy(scripts, "test", budget)?,
            // Conventional builds need the larger capacity budget.
            ["node", script] if build_entry(script) => Policy::Primary,
            ["vite", "build"]
            | ["vitest", "run"]
            | ["vitest", "run", "--project", "unit"]
            | ["wrangler", "deploy", "--dry-run"] => Policy::Primary,
            _ => return None,
        };
        if next == Policy::Primary {
            policy = next;
        }
    }
    Some(policy)
}

fn build_entry(script: &str) -> bool {
    let Some((file, extension)) = script.rsplit_once('.') else {
        return false;
    };
    matches!(extension, "ts" | "js" | "mjs")
        && matches!(file, "scripts/build" | "scripts/check-assets")
}

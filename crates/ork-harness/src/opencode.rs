//! Owned files and plugin folders that ork manages as a whole inside a harness home.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde_json::{Value, json};

use crate::file::{self, FileError};
use crate::{Obstacle, Outcome, SetupError, State, Task};

const FILES: [(&str, &str); 4] = [
    (
        "package.json",
        include_str!("../../../adapters/opencode/package.json"),
    ),
    ("ork.js", include_str!("../../../adapters/opencode/ork.js")),
    (
        "server.js",
        include_str!("../../../adapters/opencode/server.js"),
    ),
    ("tui.js", include_str!("../../../adapters/opencode/tui.js")),
];

const CONFIG: &str = "ork.json";

pub(crate) enum Owned {
    Missing,
    Current,
    Outdated,
    Foreign,
}

pub(crate) fn apply(
    task: Task,
    state: Owned,
    foreign: Obstacle,
    install: impl FnOnce() -> Result<(), FileError>,
    remove: impl FnOnce() -> Result<(), FileError>,
) -> Result<Outcome, SetupError> {
    let outcome = match (task, state) {
        (_, Owned::Foreign) => Outcome {
            state: State::Missing,
            has_changed: false,
            obstacle: (task != Task::Remove).then_some(foreign),
        },
        (Task::Install | Task::Check, Owned::Current) => Outcome {
            state: State::Installed,
            has_changed: false,
            obstacle: None,
        },
        (Task::Install, Owned::Missing | Owned::Outdated) => {
            install()?;
            Outcome {
                state: State::Installed,
                has_changed: true,
                obstacle: None,
            }
        }
        (Task::Check, Owned::Outdated) => Outcome {
            state: State::Outdated,
            has_changed: false,
            obstacle: None,
        },
        (Task::Check | Task::Remove, Owned::Missing) => Outcome {
            state: State::Missing,
            has_changed: false,
            obstacle: None,
        },
        (Task::Remove, Owned::Current | Owned::Outdated) => {
            remove()?;
            Outcome {
                state: State::Missing,
                has_changed: true,
                obstacle: None,
            }
        }
    };
    Ok(outcome)
}

pub(crate) fn handle(home: &Path, task: Task, ork: &Path) -> Result<Outcome, SetupError> {
    let dir = home.join("plugins/ork");
    let config = format!("{}\n", json!({ "ork": ork }));
    let folder = inspect(&dir, &config)?;
    apply(
        task,
        folder,
        Obstacle::ForeignPlugin,
        || write_plugin(&dir, &config),
        || remove_plugin(&dir),
    )
}

fn inspect(dir: &Path, config: &str) -> Result<Owned, FileError> {
    match fs::symlink_metadata(dir) {
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Owned::Missing),
        Err(err) => return Err(file::access_error(dir, err)),
        Ok(meta) if !meta.file_type().is_dir() => return Ok(Owned::Foreign),
        Ok(_) => {}
    }
    if !has_own_config(&dir.join(CONFIG)) {
        return Ok(Owned::Foreign);
    }
    let entries = fs::read_dir(dir).map_err(|err| file::access_error(dir, err))?;
    for entry in entries {
        let entry = entry.map_err(|err| file::access_error(dir, err))?;
        let kind = entry
            .file_type()
            .map_err(|err| file::access_error(dir, err))?;
        let name = entry.file_name();
        let known = name
            .to_str()
            .is_some_and(|n| n == CONFIG || FILES.iter().any(|(expected, _)| *expected == n));
        if !kind.is_file() || !known {
            return Ok(Owned::Foreign);
        }
    }
    let matches = |name: &str, expected: &str| {
        fs::read_to_string(dir.join(name)).ok().as_deref() == Some(expected)
    };
    let current = matches(CONFIG, config) && FILES.iter().all(|(name, text)| matches(name, text));
    Ok(if current {
        Owned::Current
    } else {
        Owned::Outdated
    })
}

fn has_own_config(path: &Path) -> bool {
    if !fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file()) {
        return false;
    }
    let Ok(text) = fs::read_to_string(path) else {
        return false;
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    map.len() == 1
        && map
            .get("ork")
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty())
}

fn write_plugin(dir: &Path, config: &str) -> Result<(), FileError> {
    fs::create_dir_all(dir).map_err(|err| file::access_error(dir, err))?;
    write_one(dir, CONFIG, config)?;
    for (name, content) in FILES {
        write_one(dir, name, content)?;
    }
    Ok(())
}

pub(crate) fn write_one(dir: &Path, name: &str, content: &str) -> Result<(), FileError> {
    let target = dir.join(name);
    if file::read(&target).ok().as_deref() == Some(content) {
        return Ok(());
    }
    let staged = ork_home::beside(&target);
    let wrote = fs::write(&staged, content).and_then(|()| fs::rename(&staged, &target));
    if let Err(err) = wrote {
        let _ = fs::remove_file(&staged);
        return Err(file::access_error(&target, err));
    }
    Ok(())
}

fn remove_plugin(dir: &Path) -> Result<(), FileError> {
    for (name, _) in FILES {
        remove_if_present(&dir.join(name))?;
    }
    remove_if_present(&dir.join(CONFIG))?;
    match fs::remove_dir(dir) {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(file::access_error(dir, err)),
        Ok(()) => Ok(()),
    }
}

pub(crate) fn remove_if_present(path: &Path) -> Result<(), FileError> {
    match fs::remove_file(path) {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(file::access_error(path, err)),
        Ok(()) => Ok(()),
    }
}

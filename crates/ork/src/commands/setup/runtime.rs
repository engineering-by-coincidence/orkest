//! Replacing the installed executable leaves existing MCP servers on the old image.

use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Command;

use ork_harness::{Harness, Part};
use serde::Serialize;

use crate::environment::Environment;

#[derive(Serialize)]
pub(super) struct Server {
    pub(super) pid: u32,
    pub(super) harness: &'static str,
}

/// Best effort. Only ask for arguments of processes that map a replaced copy of this installation.
pub(super) fn stale(environment: &Environment, program: &Path) -> Option<Vec<Server>> {
    let installed = program.canonicalize().ok()?;
    let paths = [program.to_str()?, installed.to_str()?];
    let inode = installed.metadata().ok()?.ino();
    let files = probe(
        environment,
        "lsof",
        &["-nP", "-a", "-d", "txt", "-c", "/^ork$/", "-R", "-FpRfin"],
    )?;
    let mut candidates = processes(files.strip_prefix('p')?.split("\np"));
    candidates.retain(|_, files| replaced(files, paths, inode));
    if candidates.is_empty() {
        return None;
    }
    let pids: Vec<_> = candidates.keys().map(u32::to_string).collect();
    let args = probe(
        environment,
        "ps",
        &["-ww", "-p", &pids.join(","), "-o", "pid=,args="],
    )?;
    let servers = processes(args.lines())
        .into_iter()
        .filter_map(|(pid, args)| {
            let (command, name) = args.trim_start().rsplit_once(" mcp ")?;
            let harness = Harness::from_name(name)?;
            if !candidates.contains_key(&pid)
                || !paths.contains(&command)
                || !harness.parts().contains(&Part::Server)
            {
                return None;
            }
            Some(Server {
                pid,
                harness: harness.name(),
            })
        });
    Some(servers.collect())
}

fn probe(environment: &Environment, program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(environment.find(program)?)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

/// Both tools put a PID first. Discard ambiguous observations of the same PID.
fn processes<'a>(records: impl Iterator<Item = &'a str>) -> BTreeMap<u32, &'a str> {
    let mut rows = BTreeMap::new();
    for record in records.map(str::trim_start) {
        if let Some(index) = record.find(char::is_whitespace) {
            let (pid, data) = record.split_at(index);
            if let Ok(pid @ 1..) = pid.parse::<u32>() {
                rows.entry(pid).and_modify(|row| *row = "").or_insert(data);
            }
        }
    }
    rows
}

/// Each mapped image has its own file descriptor, inode and path. Never pair fields across images.
fn replaced(files: &str, paths: [&str; 2], current: u64) -> bool {
    let mut images = files.split("\nftxt\n").skip(1).filter_map(|file| {
        let file = file.trim_end_matches('\n');
        let (inode, name) = file.rsplit_once('\n').unwrap_or(("", file));
        // Linux marks a still-mapped executable this way after an atomic install.
        let name = name.strip_prefix('n')?;
        let path = name.strip_suffix(" (deleted)").unwrap_or(name);
        paths.contains(&path).then_some(inode)
    });
    let Some(inode) = images.next().and_then(|field| field.strip_prefix('i')) else {
        return false;
    };
    images.next().is_none()
        && inode
            .parse::<u64>()
            .is_ok_and(|id| id != 0 && id != current)
}

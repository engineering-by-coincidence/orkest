//! Atomic in-place file editing with optimistic retry and one-time backup copies.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::process;

use super::copies::Tracker;
use crate::install::Log;

const ATTEMPTS: usize = 5;

struct EditTarget<'a> {
    display: &'a str,
    rel: &'a Path,
    path: &'a Path,
}

enum EditAttempt {
    Done,
    Changed(Vec<String>),
    Retry,
    Failed(String),
}

impl Tracker<'_> {
    pub(super) fn edit_file(
        &mut self,
        log: &mut Log,
        rel: &Path,
        edit: impl Fn(&str) -> Result<Option<(String, Vec<String>)>, String>,
    ) -> bool {
        self.edit_file_hooked(log, rel, edit, |_| {})
    }

    pub(super) fn edit_file_hooked(
        &mut self,
        log: &mut Log,
        rel: &Path,
        edit: impl Fn(&str) -> Result<Option<(String, Vec<String>)>, String>,
        mut before_verify: impl FnMut(usize),
    ) -> bool {
        let entry_path = self.machine.home.join(rel);
        let Ok(entry_meta) = fs::symlink_metadata(&entry_path) else {
            return true;
        };
        let display = format!("~/{}", rel.display());
        let (actual_rel, actual_path) = match self.resolve_target_paths(rel, &entry_meta) {
            Ok(pair) => pair,
            Err(msg) => {
                log.problem(&format!("{display}: {msg}"));
                return false;
            }
        };
        if self.machine.is_check {
            return self.check_edit(log, &display, &actual_path, edit);
        }
        let target = EditTarget {
            display: &display,
            rel: &actual_rel,
            path: &actual_path,
        };
        self.apply_edit(log, &target, edit, &mut before_verify)
    }

    fn check_edit(
        &mut self,
        log: &mut Log,
        display: &str,
        actual_path: &Path,
        edit: impl Fn(&str) -> Result<Option<(String, Vec<String>)>, String>,
    ) -> bool {
        let key = fs::canonicalize(actual_path).unwrap_or_else(|_| actual_path.to_path_buf());
        let before = match self
            .pending_texts
            .get(&key)
            .cloned()
            .map_or_else(|| fs::read_to_string(actual_path), Ok)
        {
            Ok(text) => text,
            Err(err) => {
                log.problem(&format!("{display}: {err}"));
                return false;
            }
        };
        match edit(&before) {
            Err(reason) => {
                log.problem(&format!("{display}: {reason}"));
                false
            }
            Ok(None) => true,
            Ok(Some((after, labels))) => {
                self.pending_texts.insert(key, after);
                self.record(log, "change", &format_change(display, &labels));
                true
            }
        }
    }

    fn apply_edit(
        &mut self,
        log: &mut Log,
        target: &EditTarget<'_>,
        edit: impl Fn(&str) -> Result<Option<(String, Vec<String>)>, String>,
        before_verify: &mut impl FnMut(usize),
    ) -> bool {
        let mut wrote_provisional = false;
        for attempt in 0..ATTEMPTS {
            let outcome = self.try_edit_once(
                target, &edit, &mut wrote_provisional, attempt, before_verify,
            );
            match outcome {
                EditAttempt::Done => return true,
                EditAttempt::Changed(labels) => {
                    self.copied_any = true;
                    self.backed_up.insert(target.rel.to_path_buf());
                    self.record(log, "change", &format_change(target.display, &labels));
                    return true;
                }
                EditAttempt::Failed(reason) => {
                    self.rollback_provisional(target.rel, wrote_provisional);
                    log.problem(&format!("{}: {reason}", target.display));
                    return false;
                }
                EditAttempt::Retry => {}
            }
        }
        self.rollback_provisional(target.rel, wrote_provisional);
        log.problem(&format!(
            "{}: another program keeps changing it",
            target.display
        ));
        false
    }

    fn try_edit_once(
        &mut self,
        target: &EditTarget<'_>,
        edit: &impl Fn(&str) -> Result<Option<(String, Vec<String>)>, String>,
        wrote_provisional: &mut bool,
        attempt: usize,
        before_verify: &mut impl FnMut(usize),
    ) -> EditAttempt {
        let (meta, before) = match fs::metadata(target.path)
            .and_then(|m| Ok((m, fs::read_to_string(target.path)?)))
        {
            Ok(pair) => pair,
            Err(err) => return EditAttempt::Failed(err.to_string()),
        };
        let (after, labels) = match edit(&before) {
            Err(reason) => return EditAttempt::Failed(reason),
            Ok(None) => {
                self.rollback_provisional(target.rel, *wrote_provisional);
                return EditAttempt::Done;
            }
            Ok(Some(res)) => res,
        };
        if !self.backed_up.contains(target.rel) {
            if let Err(err) = self.write_backup(target.rel, before.as_bytes(), &meta.permissions())
            {
                return EditAttempt::Failed(err.to_string());
            }
            *wrote_provisional = true;
        }
        before_verify(attempt);
        match swap_if_unchanged(target.path, &before, &after, &meta.permissions(), attempt) {
            Ok(true) => EditAttempt::Changed(labels),
            Ok(false) => EditAttempt::Retry,
            Err(err) => EditAttempt::Failed(err.to_string()),
        }
    }

    fn rollback_provisional(&self, rel: &Path, wrote_provisional: bool) {
        if wrote_provisional && !self.backed_up.contains(rel) {
            let _ = fs::remove_file(self.machine.copies.join("home").join(rel));
        }
        self.cleanup_unused_copies();
    }

    pub(super) fn resolve_move_target(
        &self,
        rel: &Path,
    ) -> Result<(PathBuf, PathBuf), &'static str> {
        if !has_symlink_ancestor(&self.machine.home, rel) {
            return Ok((rel.to_path_buf(), self.machine.home.join(rel)));
        }
        let parent = rel.parent().unwrap_or_else(|| Path::new(""));
        let fname = rel.file_name().ok_or("invalid file name")?;
        let canon_parent =
            fs::canonicalize(self.machine.home.join(parent)).map_err(|_| "broken symbolic link")?;
        let real_parent = canon_parent
            .strip_prefix(&self.canon_home)
            .map_err(|_| "links outside ~, left unchanged")?;
        let actual_rel = real_parent.join(fname);
        let actual_src = self.machine.home.join(&actual_rel);
        if fs::symlink_metadata(&actual_src).is_err() {
            return Err("broken symbolic link");
        }
        Ok((actual_rel, actual_src))
    }

    pub(super) fn resolve_target_paths(
        &self,
        rel: &Path,
        entry_meta: &fs::Metadata,
    ) -> Result<(PathBuf, PathBuf), &'static str> {
        if !entry_meta.file_type().is_symlink() && !has_symlink_ancestor(&self.machine.home, rel) {
            return Ok((rel.to_path_buf(), self.machine.home.join(rel)));
        }
        let canon =
            fs::canonicalize(self.machine.home.join(rel)).map_err(|_| "broken symbolic link")?;
        let target_rel = canon
            .strip_prefix(&self.canon_home)
            .map_err(|_| "links outside ~, left unchanged")?
            .to_path_buf();
        let target_path = self.machine.home.join(&target_rel);
        Ok((target_rel, target_path))
    }
}

pub(super) fn resolve_target_under(
    root: &Path,
    rel: &Path,
    entry_meta: &fs::Metadata,
) -> Result<(PathBuf, PathBuf), String> {
    if !entry_meta.file_type().is_symlink() && !has_symlink_ancestor(root, rel) {
        return Ok((rel.to_path_buf(), root.join(rel)));
    }
    let canon_root = fs::canonicalize(root).map_err(|_| "broken symbolic link".to_owned())?;
    let canon = fs::canonicalize(root.join(rel)).map_err(|_| "broken symbolic link".to_owned())?;
    let target_rel = canon
        .strip_prefix(&canon_root)
        .map_err(|_| format!("links outside {}, left unchanged", root.display()))?
        .to_path_buf();
    Ok((target_rel.clone(), root.join(target_rel)))
}

fn has_symlink_ancestor(home: &Path, rel: &Path) -> bool {
    let Some(parent) = rel.parent() else {
        return false;
    };
    let mut cur = home.to_path_buf();
    for comp in parent.components() {
        cur.push(comp);
        if fs::symlink_metadata(&cur).is_ok_and(|m| m.file_type().is_symlink()) {
            return true;
        }
    }
    false
}

pub(super) fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                let _ = out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn format_change(display: &str, labels: &[String]) -> String {
    if labels.is_empty() {
        display.to_owned()
    } else {
        format!("{display}: {}", labels.join(", "))
    }
}

fn swap_if_unchanged(
    path: &Path,
    before: &str,
    after: &str,
    perms: &fs::Permissions,
    attempt: usize,
) -> io::Result<bool> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temp = path.with_file_name(format!(".{name}.ork-install-{}-{attempt}", process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    let outcome = (|| -> io::Result<bool> {
        file.write_all(after.as_bytes())?;
        file.set_permissions(perms.clone())?;
        file.sync_all()?;
        if fs::read_to_string(path)? != before {
            return Ok(false);
        }
        fs::rename(&temp, path)?;
        Ok(true)
    })();
    if !matches!(outcome, Ok(true)) {
        let _ = fs::remove_file(&temp);
    }
    outcome
}

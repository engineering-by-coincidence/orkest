//! Moving files away and editing shared configuration files with rollback copies.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process;

use crate::install::{Log, Machine};

const ATTEMPTS: usize = 5;

#[derive(Default)]
pub(super) struct Flags {
    pub(super) had_quota_display: bool,
    pub(super) herdr_unlink_failed: bool,
    pub(super) setup_skipped: bool,
}

pub(crate) struct MovedOrk {
    pub(super) original: PathBuf,
    pub(super) backup: PathBuf,
    pub(super) invoke: PathBuf,
}

struct EditTarget<'a> {
    display: &'a str,
    rel: &'a Path,
    path: &'a Path,
}

pub(super) struct Tracker<'a> {
    pub(super) machine: &'a Machine<'a>,
    pub(super) canon_home: PathBuf,
    pub(super) copied_any: bool,
    pub(super) switched: bool,
    pub(super) flags: Flags,
    backed_up: BTreeSet<PathBuf>,
    pub(super) pending_texts: BTreeMap<PathBuf, String>,
}

impl<'a> Tracker<'a> {
    pub(super) fn new(machine: &'a Machine<'a>) -> Self {
        let canon_home = fs::canonicalize(&machine.home).unwrap_or_else(|_| machine.home.clone());
        Self {
            machine,
            canon_home,
            copied_any: false,
            switched: false,
            flags: Flags::default(),
            backed_up: BTreeSet::new(),
            pending_texts: BTreeMap::new(),
        }
    }

    pub(super) fn record(&mut self, log: &mut Log, verb: &str, detail: &str) {
        self.switched = true;
        log.action(verb, detail);
    }

    pub(super) fn rel_of(&self, abs: &Path) -> Option<PathBuf> {
        abs.strip_prefix(&self.machine.home)
            .or_else(|_| abs.strip_prefix(&self.canon_home))
            .ok()
            .map(Path::to_path_buf)
    }

    pub(super) fn tilde_of(&self, abs: &Path) -> String {
        self.rel_of(abs).map_or_else(
            || abs.display().to_string(),
            |rel| format!("~/{}", rel.display()),
        )
    }

    pub(super) fn move_away(&mut self, log: &mut Log, rel: &Path) -> bool {
        if fs::symlink_metadata(self.machine.home.join(rel)).is_err() {
            return false;
        }
        let display = format!("~/{}", rel.display());
        let (actual_rel, actual_src) = match self.resolve_move_target(rel) {
            Ok(pair) => pair,
            Err(msg) => {
                log.problem(&format!("{display}: {msg}"));
                return false;
            }
        };
        if self.machine.is_check {
            self.record(log, "move", &display);
            return true;
        }
        let dst = match self.ensure_copy_parent(&actual_rel) {
            Ok(path) => path,
            Err(err) => {
                log.problem(&format!("{display}: {err}"));
                self.cleanup_unused_copies();
                return false;
            }
        };
        if let Err(err) = fs::rename(&actual_src, &dst) {
            log.problem(&format!("{display}: {err}"));
            self.cleanup_unused_copies();
            return false;
        }
        self.copied_any = true;
        self.record(log, "move", &display);
        true
    }

    /// Moves `~/.local/bin/ork` into the copies directory before renaming the new binary into
    /// place, returning its paths for post-install `update disable` or rollback.
    pub(super) fn stage_move_ork(&mut self, rel: &Path) -> Result<Option<MovedOrk>, String> {
        let display = format!("~/{}", rel.display());
        let (actual_rel, actual_src) = self
            .resolve_move_target(rel)
            .map_err(|msg| format!("{display}: {msg}"))?;
        if self.machine.is_check {
            return Ok(None);
        }
        let dst = self.ensure_copy_parent(&actual_rel).map_err(|err| {
            self.cleanup_unused_copies();
            format!("{display}: {err}")
        })?;
        let invoke = resolve_invoke_target(&actual_src, &dst);
        if let Err(err) = fs::rename(&actual_src, &dst) {
            self.cleanup_unused_copies();
            return Err(format!("{display}: {err}"));
        }
        Ok(Some(MovedOrk {
            original: actual_src,
            backup: dst,
            invoke,
        }))
    }

    /// Saves a pre-change copy of a file that an external tool (`ork setup`, `herdr`, or the
    /// previous `ork update disable`) is about to modify. Counts as a switch.
    pub(super) fn backup_before_external(&mut self, rel: &Path) -> Result<(), String> {
        let entry_path = self.machine.home.join(rel);
        let Ok(entry_meta) = fs::symlink_metadata(&entry_path) else {
            return Ok(());
        };
        let display = format!("~/{}", rel.display());
        let (actual_rel, actual_path) = self
            .resolve_target_paths(rel, &entry_meta)
            .map_err(|msg| format!("{display}: {msg}"))?;
        self.switched = true;
        if self.machine.is_check || self.backed_up.contains(&actual_rel) {
            return Ok(());
        }
        let meta = fs::metadata(&actual_path).map_err(|e| format!("{display}: {e}"))?;
        let bytes = fs::read(&actual_path).map_err(|e| format!("{display}: {e}"))?;
        let dst = self.ensure_copy_parent(&actual_rel).map_err(|e| {
            self.cleanup_unused_copies();
            format!("{display}: {e}")
        })?;
        if let Err(err) =
            fs::write(&dst, &bytes).and_then(|()| fs::set_permissions(&dst, meta.permissions()))
        {
            let _ = fs::remove_file(&dst);
            self.cleanup_unused_copies();
            return Err(format!("{display}: {err}"));
        }
        self.copied_any = true;
        self.backed_up.insert(actual_rel);
        Ok(())
    }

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

    fn resolve_move_target(&self, rel: &Path) -> Result<(PathBuf, PathBuf), &'static str> {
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

    fn resolve_target_paths(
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
            if let Err(err) = self.write_backup(target.rel, &before, &meta.permissions()) {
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

    fn write_backup(&self, rel: &Path, text: &str, perms: &fs::Permissions) -> io::Result<()> {
        let dst = self.ensure_copy_parent(rel)?;
        fs::write(&dst, text.as_bytes())?;
        fs::set_permissions(&dst, perms.clone())
    }

    fn rollback_provisional(&self, rel: &Path, wrote_provisional: bool) {
        if wrote_provisional && !self.backed_up.contains(rel) {
            let _ = fs::remove_file(self.machine.copies.join("home").join(rel));
        }
        self.cleanup_unused_copies();
    }

    fn ensure_copy_parent(&self, rel: &Path) -> io::Result<PathBuf> {
        if !self.machine.copies.exists() {
            fs::create_dir_all(&self.machine.copies)?;
            fs::set_permissions(&self.machine.copies, fs::Permissions::from_mode(0o700))?;
        }
        let copies_home = self.machine.copies.join("home");
        if !copies_home.exists() {
            fs::create_dir(&copies_home)?;
            if let Ok(home_meta) = fs::metadata(&self.machine.home) {
                let _ = fs::set_permissions(&copies_home, home_meta.permissions());
            }
        }
        if let Some(parent) = rel.parent() {
            create_copy_ancestors(&self.machine.home, &copies_home, parent)?;
        }
        Ok(copies_home.join(rel))
    }

    pub(super) fn cleanup_unused_copies(&self) {
        if !self.copied_any && self.machine.copies.exists() {
            let _ = fs::remove_dir_all(&self.machine.copies);
        }
    }

    pub(super) fn read_effective(&self, path: &Path) -> Option<String> {
        if self.machine.is_check
            && let Ok(canon) = fs::canonicalize(path)
            && let Some(staged) = self.pending_texts.get(&canon)
        {
            return Some(staged.clone());
        }
        fs::read_to_string(path).ok()
    }
}

enum EditAttempt {
    Done,
    Changed(Vec<String>),
    Retry,
    Failed(String),
}

fn format_change(display: &str, labels: &[String]) -> String {
    if labels.is_empty() {
        display.to_owned()
    } else {
        format!("{display}: {}", labels.join(", "))
    }
}

fn create_copy_ancestors(home: &Path, copies_home: &Path, parent: &Path) -> io::Result<()> {
    let mut cur = PathBuf::new();
    for component in parent.components() {
        cur.push(component);
        let dir = copies_home.join(&cur);
        if dir.exists() {
            continue;
        }
        fs::create_dir(&dir)?;
        if let Ok(meta) = fs::symlink_metadata(home.join(&cur)) {
            let _ = fs::set_permissions(&dir, meta.permissions());
        }
    }
    Ok(())
}

fn resolve_invoke_target(actual_src: &Path, backup: &Path) -> PathBuf {
    if let Ok(raw) = fs::read_link(actual_src)
        && raw.is_relative()
        && let Some(parent) = actual_src.parent()
    {
        return normalize_lexical(&parent.join(raw));
    }
    backup.to_path_buf()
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

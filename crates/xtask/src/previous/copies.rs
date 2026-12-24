//! Moving files away and saving atomic rollback copies before changes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) use super::copies_edit::normalize_lexical;
use super::copies_edit::resolve_target_under;
use crate::install::{Log, Machine};
use crate::install_report::shell_word;

static TEMP_SEQ: AtomicUsize = AtomicUsize::new(1);

#[derive(Default)]
pub(super) struct Flags {
    pub(super) had_quota_display: bool,
    pub(super) herdr_unlink_failed: bool,
    pub(super) zshrc_replaced: bool,
}

pub(crate) struct MovedOrk {
    pub(super) original: PathBuf,
    pub(super) backup: PathBuf,
    pub(super) invoke: PathBuf,
}

struct StagedCopy {
    slot: &'static str,
    root: PathBuf,
    rel: PathBuf,
    key: PathBuf,
    display: String,
    bytes: Vec<u8>,
    perms: fs::Permissions,
    switches: bool,
}

pub(super) struct Tracker<'a> {
    pub(super) machine: &'a Machine<'a>,
    pub(super) canon_home: PathBuf,
    pub(super) copied_any: bool,
    pub(super) switched: bool,
    pub(super) flags: Flags,
    pub(super) uid: Option<String>,
    pub(super) backed_up: BTreeSet<PathBuf>,
    extra_roots: Vec<(&'static str, PathBuf)>,
    created_copy_dirs: Vec<PathBuf>,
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
            uid: None,
            backed_up: BTreeSet::new(),
            extra_roots: Vec::new(),
            created_copy_dirs: Vec::new(),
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

    pub(super) fn extra_rollback_copies(&self, copies_tilde: &str) -> Vec<String> {
        self.extra_roots
            .iter()
            .map(|(slot, root)| {
                let dst = format!("{}/", root.display());
                format!("cp -pPR {copies_tilde}/{slot}/. {}", shell_word(&dst))
            })
            .collect()
    }

    /// Reads and copies every existing target file in `targets` before anything is changed. If any
    /// file cannot be copied, cleans up any created copy directories and returns the reason.
    pub(super) fn backup_setup_files(
        &mut self,
        targets: &[PathBuf],
        has_marker: impl Fn(&str) -> bool,
    ) -> Result<(), String> {
        let mut staged = Vec::new();
        for abs in targets {
            if let Some(item) = self.stage_setup_copy(abs, &has_marker)? {
                staged.push(item);
            }
        }
        if staged.iter().any(|item| item.switches) {
            self.switched = true;
        }
        if staged.is_empty() {
            return Ok(());
        }
        if self.machine.is_check {
            return check_copies_creatable(&self.machine.copies)
                .map_err(|err| format!("{}: {err}", self.tilde_of(&self.machine.copies)));
        }
        self.commit_staged_copies(staged)
    }

    fn stage_setup_copy(
        &self,
        abs: &Path,
        has_marker: &impl Fn(&str) -> bool,
    ) -> Result<Option<StagedCopy>, String> {
        let Ok(entry_meta) = fs::symlink_metadata(abs) else {
            return Ok(None);
        };
        let (slot, root, display, actual_rel, actual_path, key) =
            self.resolve_setup_target(abs, &entry_meta)?;
        let meta = fs::metadata(&actual_path).map_err(|e| format!("{display}: {e}"))?;
        if !meta.is_file() {
            return Err(format!("{display}: not a regular file"));
        }
        let bytes = fs::read(&actual_path).map_err(|e| format!("{display}: {e}"))?;
        let switches = has_marker(&String::from_utf8_lossy(&bytes));
        Ok(Some(StagedCopy {
            slot,
            root,
            rel: actual_rel,
            key,
            display,
            bytes,
            perms: meta.permissions(),
            switches,
        }))
    }

    fn resolve_setup_target(
        &self,
        abs: &Path,
        entry_meta: &fs::Metadata,
    ) -> Result<(&'static str, PathBuf, String, PathBuf, PathBuf, PathBuf), String> {
        if let Some(rel) = self.rel_of(abs) {
            let display = format!("~/{}", rel.display());
            let home_meta = fs::symlink_metadata(self.machine.home.join(&rel));
            let meta_ref = home_meta.as_ref().unwrap_or(entry_meta);
            let (actual_rel, actual_path) = self
                .resolve_target_paths(&rel, meta_ref)
                .map_err(|msg| format!("{display}: {msg}"))?;
            let key = actual_rel.clone();
            return Ok((
                "home",
                self.machine.home.clone(),
                display,
                actual_rel,
                actual_path,
                key,
            ));
        }
        let display = abs.display().to_string();
        let Some((slot, ext_root)) = self.external_root_of(abs) else {
            return Err(format!("{display}: outside ~, left unchanged"));
        };
        let rel = abs
            .strip_prefix(&ext_root)
            .map_err(|_| format!("{display}: outside ~, left unchanged"))?;
        let (actual_rel, actual_path) = resolve_target_under(&ext_root, rel, entry_meta)
            .map_err(|msg| format!("{display}: {msg}"))?;
        let key = Path::new("@ext").join(slot).join(&actual_rel);
        Ok((slot, ext_root, display, actual_rel, actual_path, key))
    }

    fn external_root_of(&self, abs: &Path) -> Option<(&'static str, PathBuf)> {
        let candidates = [
            ("claude-config-dir", self.machine.claude_home.as_ref()),
            ("codex-home", self.machine.codex_home.as_ref()),
        ];
        for (slot, opt_root) in candidates {
            if let Some(root) = opt_root
                && abs.starts_with(root)
            {
                return Some((slot, root.clone()));
            }
        }
        None
    }

    fn commit_staged_copies(&mut self, staged: Vec<StagedCopy>) -> Result<(), String> {
        self.created_copy_dirs = missing_ancestors(&self.machine.copies);
        for item in staged {
            let write_res = self
                .ensure_slot_parent(item.slot, &item.root, &item.rel)
                .and_then(|dst| self.write_copy_to(&dst, &item.bytes, &item.perms));
            if let Err(err) = write_res {
                self.discard_all_copies();
                return Err(format!("{}: {err}", item.display));
            }
            self.backed_up.insert(item.key);
            if item.slot != "home" && !self.extra_roots.iter().any(|(slot, _)| *slot == item.slot) {
                self.extra_roots.push((item.slot, item.root));
            }
        }
        self.copied_any = true;
        Ok(())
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
        if let Err(err) = self.write_backup(&actual_rel, &bytes, &meta.permissions()) {
            self.cleanup_unused_copies();
            return Err(format!("{display}: {err}"));
        }
        self.copied_any = true;
        self.backed_up.insert(actual_rel);
        Ok(())
    }

    pub(super) fn write_backup(
        &self,
        rel: &Path,
        bytes: &[u8],
        perms: &fs::Permissions,
    ) -> io::Result<()> {
        let dst = self.ensure_copy_parent(rel)?;
        self.write_copy_to(&dst, bytes, perms)
    }

    fn write_copy_to(&self, dst: &Path, bytes: &[u8], perms: &fs::Permissions) -> io::Result<()> {
        self.write_copy_to_hooked(dst, bytes, perms, |from, to| fs::rename(from, to))
    }

    /// Writes `bytes` to a temporary file directly inside `machine.copies` (outside `home/` and any
    /// other restorable subtree), syncs it, and renames it into `dst`.
    pub(super) fn write_copy_to_hooked(
        &self,
        dst: &Path,
        bytes: &[u8],
        perms: &fs::Permissions,
        rename_fn: impl FnOnce(&Path, &Path) -> io::Result<()>,
    ) -> io::Result<()> {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let temp = self
            .machine
            .copies
            .join(format!(".tmp-{}-{seq}", process::id()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        let outcome = (|| -> io::Result<()> {
            file.write_all(bytes)?;
            file.set_permissions(perms.clone())?;
            file.sync_all()?;
            drop(file);
            rename_fn(&temp, dst)
        })();
        if outcome.is_err() {
            let _ = fs::remove_file(&temp);
        }
        outcome
    }

    pub(super) fn ensure_copy_parent(&self, rel: &Path) -> io::Result<PathBuf> {
        self.ensure_slot_parent("home", &self.machine.home, rel)
    }

    fn ensure_slot_parent(&self, slot: &str, root: &Path, rel: &Path) -> io::Result<PathBuf> {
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
        let slot_root = self.machine.copies.join(slot);
        if !slot_root.exists() {
            fs::create_dir(&slot_root)?;
            if let Ok(root_meta) = fs::metadata(root) {
                let _ = fs::set_permissions(&slot_root, root_meta.permissions());
            }
        }
        if let Some(parent) = rel.parent() {
            create_copy_ancestors(root, &slot_root, parent)?;
        }
        Ok(slot_root.join(rel))
    }

    pub(super) fn cleanup_unused_copies(&self) {
        if !self.copied_any && self.machine.copies.exists() {
            let _ = fs::remove_dir_all(&self.machine.copies);
        }
    }

    pub(super) fn discard_all_copies(&mut self) {
        if self.machine.copies.exists() {
            let _ = fs::remove_dir_all(&self.machine.copies);
        }
        for dir in self.created_copy_dirs.drain(..).rev() {
            let _ = fs::remove_dir(dir);
        }
        self.copied_any = false;
        self.backed_up.clear();
        self.extra_roots.clear();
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

fn check_copies_creatable(copies: &Path) -> io::Result<()> {
    for ancestor in copies.ancestors() {
        if let Ok(meta) = fs::symlink_metadata(ancestor) {
            return if meta.is_dir() {
                Ok(())
            } else {
                Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "not a directory",
                ))
            };
        }
    }
    Ok(())
}

fn missing_ancestors(copies: &Path) -> Vec<PathBuf> {
    let mut missing: Vec<PathBuf> = copies
        .ancestors()
        .skip(1)
        .take_while(|p| !p.as_os_str().is_empty() && fs::symlink_metadata(p).is_err())
        .map(Path::to_path_buf)
        .collect();
    missing.reverse();
    missing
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

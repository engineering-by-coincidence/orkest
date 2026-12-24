//! Removing and migrating the previous tool during `cargo xtask install`.
//!
//! Everything that knows the previous tool lives in this file and under `crates/xtask/src/previous/`.
//! When the last machine has switched, delete that directory, this file, `mod previous;` in
//! `main.rs`, and the `previous::` calls in `install.rs`.

mod configs;
mod copies;
mod copies_edit;
mod herdr_app;
mod json;
mod json_edit;
mod leftovers;
mod move_away;
mod services;
mod shell;
mod toml;
mod toml_scan;

#[cfg(test)]
mod json_tests;
#[cfg(test)]
mod tests_copies;
#[cfg(test)]
mod tests_edge_cases;
#[cfg(test)]
mod tests_fixture;
#[cfg(test)]
mod tests_homes;
#[cfg(test)]
mod tests_lookalikes;
#[cfg(test)]
mod tests_mock_host;
#[cfg(test)]
mod tests_round2;
#[cfg(test)]
mod tests_safety;
#[cfg(test)]
mod toml_tests;

use std::io;
use std::path::Path;

pub(crate) use copies::MovedOrk;

use crate::install::{Log, Machine};

pub(crate) struct Migration<'a> {
    tracker: copies::Tracker<'a>,
}

/// True when `path` is `~/.local/bin/ork` belonging to the previous tool.
pub(crate) fn is_ork_command(path: &Path) -> bool {
    move_away::is_ork_command(path)
}

pub(crate) fn begin<'a>(machine: &'a Machine<'a>) -> Migration<'a> {
    Migration {
        tracker: copies::Tracker::new(machine),
    }
}

impl Migration<'_> {
    /// Copies every existing file that `ork setup` may rewrite before anything on the machine is
    /// changed.
    pub(crate) fn backup_setup_targets(&mut self) -> Result<(), String> {
        configs::backup_files_before_setup(&mut self.tracker)
    }

    /// Removes pre-change setup copies if placing `~/.local/bin/ork` fails before anything in the
    /// home directory was modified.
    pub(crate) fn discard_pre_change_copies(&mut self) {
        self.tracker.discard_all_copies();
    }

    /// Moves the previous `~/.local/bin/ork` into the copies directory before the new binary is
    /// renamed into place.
    pub(crate) fn prepare_ork_replacement(&mut self) -> Result<Option<MovedOrk>, String> {
        move_away::prepare_previous_ork_replacement(&mut self.tracker)
    }

    /// Records the move of `~/.local/bin/ork` and turns the previous tool's self-update off once
    /// the new binary is safely in place.
    pub(crate) fn finish_ork_replacement(&mut self, log: &mut Log, moved: Option<&MovedOrk>) {
        move_away::finish_previous_ork_replacement(&mut self.tracker, log, moved);
    }

    /// Restores `~/.local/bin/ork` when renaming the new binary into place fails. Keeps the copies
    /// directory and returns the backup path (formatted with `~`) if restoring also fails.
    pub(crate) fn rollback_ork_replacement(
        &mut self,
        moved: &MovedOrk,
        restore: impl FnOnce(&Path, &Path) -> io::Result<()>,
    ) -> Result<(), String> {
        match restore(&moved.backup, &moved.original) {
            Ok(()) => {
                self.tracker.discard_all_copies();
                Ok(())
            }
            Err(_) => Err(self.tracker.tilde_of(&moved.backup)),
        }
    }

    /// Unloads non-mail login items, moves files away, cleans configuration entries and updates
    /// `~/.zshrc` before moving the generated shell wrappers.
    pub(crate) fn take_out_before_setup(&mut self, log: &mut Log) {
        let alias_lines = move_away::capture_shell_aliases(&self.tracker.machine.home);
        services::stop_and_move_login_items(&mut self.tracker, log);
        move_away::move_non_shell_files(&mut self.tracker, log);
        configs::edit_all_configs(&mut self.tracker, log);
        if configs::edit_zshrc(&mut self.tracker, log, &alias_lines) {
            move_away::move_shell_files(&mut self.tracker, log);
        }
    }

    /// Unloads and moves `dev.loftshed.agent-mailbox` and stops its daemon once `ork setup` has
    /// succeeded.
    pub(crate) fn stop_mail_service(&mut self, log: &mut Log) {
        services::stop_mail_service(&mut self.tracker, log);
    }

    pub(crate) fn has_pending_mail_service(&self) -> bool {
        services::has_pending_mail_service(&self.tracker)
    }

    /// Updates Herdr Desktop layouts, keys and programs and moves the old mods away.
    pub(crate) fn migrate_herdr_desktop(&mut self, log: &mut Log) {
        herdr_app::migrate(&mut self.tracker, log);
    }

    pub(crate) fn had_quota_display(&self) -> bool {
        self.tracker.flags.had_quota_display
    }

    pub(crate) fn copied_any(&self) -> bool {
        self.tracker.copied_any
    }

    pub(crate) fn extra_rollback_copies(&self, copies_tilde: &str) -> Vec<String> {
        self.tracker.extra_rollback_copies(copies_tilde)
    }

    pub(crate) fn left_for_you(&self, ork_existed_before: bool) -> Vec<String> {
        leftovers::collect_notes(&self.tracker, ork_existed_before)
    }
}

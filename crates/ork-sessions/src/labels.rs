//! Whether the terminal of a session still shows what was on file before.

use std::fs;

use crate::{BEHIND, Session, Sessions, remove};

impl Sessions {
    /// Notes whether the labels of a session were written, so that its next event can do it if not.
    pub fn note_labels(&self, session: &Session, are_written: bool) {
        let path = self
            .path(&session.harness, &session.id)
            .with_extension(BEHIND);
        // Without the note, only a later change of the session brings its labels up to date.
        let _ = if are_written {
            remove(&path)
        } else {
            fs::write(&path, "")
        };
    }

    /// True when the labels of a session could not be written the last time.
    pub fn has_old_labels(&self, harness: &str, id: &str) -> bool {
        self.path(harness, id).with_extension(BEHIND).exists()
    }
}

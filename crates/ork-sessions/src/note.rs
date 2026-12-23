//! What a hook saw before the agent of a session began its first turn.

use std::{fs, io};

use ork_home::replace;
use serde::{Deserialize, Serialize};

use crate::{NOTE, Session, Sessions, remove};

#[derive(Deserialize, Serialize)]
struct Note {
    /// The process of the session that this waits for.
    process: u32,
    text: String,
}

impl Sessions {
    /// Keeps a text for the first prompt of a session, or clears any earlier one when empty.
    pub fn set_note(&self, session: &Session, text: Option<&str>) -> io::Result<()> {
        let path = self
            .path(&session.harness, &session.id)
            .with_extension(NOTE);
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            return remove(&path);
        };
        let note = Note {
            process: session.process,
            text: text.to_owned(),
        };
        replace(&path, &serde_json::to_vec(&note)?)
    }

    /// Takes the text that was kept for the first prompt of this session, once.
    pub fn take_note(&self, session: &Session) -> Option<String> {
        let path = self
            .path(&session.harness, &session.id)
            .with_extension(NOTE);
        let bytes = fs::read(&path).ok()?;
        let _ = remove(&path);
        let note: Note = serde_json::from_slice(&bytes).ok()?;
        (note.process == session.process).then_some(note.text)
    }
}

//! Reading the effort of a turn from the end of a Codex transcript.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

use crate::Effort;

/// The most bytes read from the end of a transcript.
const TAIL: u64 = 256 * 1024;

/// The effort named in the latest `turn_context` line near the end of the file, if the file is
/// readable and holds one.
pub(crate) fn codex_effort(path: &str) -> Option<Effort> {
    let path = Path::new(path);
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let start = meta.len().saturating_sub(TAIL);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL).read_to_end(&mut bytes).ok()?;
    let tail = String::from_utf8_lossy(&bytes);
    for line in tail.lines().rev() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if entry.get("type").and_then(Value::as_str) != Some("turn_context") {
            continue;
        }
        let payload = entry.get("payload")?.as_object()?;
        return match payload.get("effort") {
            None | Some(Value::Null) => Some(Effort::Default),
            Some(Value::String(level)) if level.is_empty() => Some(Effort::Default),
            Some(Value::String(level)) => Some(Effort::Named(level.clone())),
            Some(_) => None,
        };
    }
    None
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use super::{TAIL, codex_effort};
    use crate::Effort;

    #[test]
    fn only_the_last_quarter_megabyte_is_read() {
        let directory = std::env::temp_dir().join(format!("ork-transcript-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let file = directory.join("session.jsonl");
        let path = file.to_str().unwrap();

        assert_eq!(codex_effort(directory.to_str().unwrap()), None);
        assert_eq!(codex_effort(path), None);

        let turn = |effort| {
            json!({ "type": "turn_context", "payload": { "model": "gpt-5.4", "effort": effort } })
                .to_string()
        };
        let filler = json!({ "type": "event", "text": "x".repeat(1000) }).to_string() + "\n";
        let big = filler.repeat(usize::try_from(TAIL / 1000 + 20).unwrap());

        // An old turn before the last 256 KB is out of reach.
        fs::write(&file, format!("{}\n{big}", turn(json!("low")))).unwrap();
        assert_eq!(codex_effort(path), None);

        // One near the end is found, even when the window cuts the first line in two.
        fs::write(&file, format!("{big}{}\n", turn(json!("high")))).unwrap();
        assert_eq!(codex_effort(path), Some(Effort::Named("high".to_owned())));

        // A later turn with null means the default effort.
        fs::write(
            &file,
            format!("{}\n{}\nnot json\n", turn(json!("high")), turn(json!(null))),
        )
        .unwrap();
        assert_eq!(codex_effort(path), Some(Effort::Default));

        // An odd value is ignored.
        fs::write(&file, format!("{}\n", turn(json!(42)))).unwrap();
        assert_eq!(codex_effort(path), None);

        let _ = fs::remove_dir_all(directory);
    }
}

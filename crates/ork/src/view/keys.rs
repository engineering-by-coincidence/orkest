//! What someone presses, out of the bytes that a terminal sends for it.

use super::Page;

/// The longest sequence that makes sense. What goes on after that is noise.
const LONGEST: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Key {
    Open(Page),
    Next,
    Previous,
    Scroll(Scroll),
    Close,
    /// Ctrl-C.
    Interrupt,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Scroll {
    Up,
    Down,
    PageUp,
    PageDown,
    Start,
    End,
}

/// Takes in bytes as they come. An escape sequence can arrive in several pieces.
#[derive(Default)]
pub(crate) struct Keys {
    sequence: Vec<u8>,
    /// What someone pastes was not meant for this. The terminal says where it begins and ends.
    is_paste: bool,
}

impl Keys {
    pub(crate) fn read(&mut self, bytes: &[u8]) -> Vec<Key> {
        let keys = bytes.iter().filter_map(|byte| {
            let was_paste = self.is_paste;
            let key = self.take(*byte);
            key.filter(|key| !was_paste || *key == Key::Interrupt)
        });
        keys.collect()
    }

    fn take(&mut self, byte: u8) -> Option<Key> {
        match (self.sequence.as_slice(), byte) {
            // It is the start of a sequence, whatever came before it.
            (_, 0x1b) => {
                self.sequence = vec![byte];
                None
            }
            ([], _) => letter(byte),
            ([_], b'[' | b'O') => {
                self.sequence.push(byte);
                None
            }
            // That was the Escape key, which does nothing here.
            ([_], _) => {
                self.sequence.clear();
                letter(byte)
            }
            // The numbers in between say more about the key, up to the byte that ends it.
            ([_, _, numbers @ ..], b' '..=b'?') => {
                if numbers.len() < LONGEST {
                    self.sequence.push(byte);
                } else {
                    self.sequence.clear();
                }
                None
            }
            ([_, _, numbers @ ..], _) => {
                let key = special(numbers, byte);
                match (byte, numbers) {
                    (b'~', b"200") => self.is_paste = true,
                    (b'~', b"201") => self.is_paste = false,
                    _ => {}
                }
                self.sequence.clear();
                key
            }
        }
    }
}

fn letter(byte: u8) -> Option<Key> {
    Some(match byte {
        b'1' => Key::Open(Page::Overview),
        b'2' => Key::Open(Page::Activity),
        b'3' => Key::Open(Page::Raw),
        b'\t' => Key::Next,
        b'k' => Key::Scroll(Scroll::Up),
        b'j' => Key::Scroll(Scroll::Down),
        b'g' => Key::Scroll(Scroll::Start),
        b'G' => Key::Scroll(Scroll::End),
        b'q' => Key::Close,
        0x03 => Key::Interrupt,
        _ => return None,
    })
}

/// A key that sends a sequence. One with Shift or Ctrl adds a number, and does the same.
fn special(numbers: &[u8], last: u8) -> Option<Key> {
    let number = numbers.split(|it| *it == b';').next().unwrap_or_default();
    Some(match (last, number) {
        (b'A', _) => Key::Scroll(Scroll::Up),
        (b'B', _) => Key::Scroll(Scroll::Down),
        (b'C', _) => Key::Next,
        (b'D' | b'Z', _) => Key::Previous,
        (b'H', _) | (b'~', b"1" | b"7") => Key::Scroll(Scroll::Start),
        (b'F', _) | (b'~', b"4" | b"8") => Key::Scroll(Scroll::End),
        (b'~', b"5") => Key::Scroll(Scroll::PageUp),
        (b'~', b"6") => Key::Scroll(Scroll::PageDown),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::{Key, Keys, Page, Scroll};

    fn press(bytes: &str) -> Vec<Key> {
        Keys::default().read(bytes.as_bytes())
    }

    #[test]
    fn letters_and_sequences_are_keys() {
        for (bytes, key) in [
            ("1", Key::Open(Page::Overview)),
            ("2", Key::Open(Page::Activity)),
            ("3", Key::Open(Page::Raw)),
            ("\t", Key::Next),
            ("\x1b[C", Key::Next),
            ("\x1bOC", Key::Next),
            ("\x1b[D", Key::Previous),
            ("\x1b[Z", Key::Previous),
            ("k", Key::Scroll(Scroll::Up)),
            ("\x1b[A", Key::Scroll(Scroll::Up)),
            ("\x1b[1;2A", Key::Scroll(Scroll::Up)),
            ("j", Key::Scroll(Scroll::Down)),
            ("\x1bOB", Key::Scroll(Scroll::Down)),
            ("\x1b[5~", Key::Scroll(Scroll::PageUp)),
            ("\x1b[6;5~", Key::Scroll(Scroll::PageDown)),
            ("g", Key::Scroll(Scroll::Start)),
            ("\x1b[H", Key::Scroll(Scroll::Start)),
            ("\x1b[1~", Key::Scroll(Scroll::Start)),
            ("G", Key::Scroll(Scroll::End)),
            ("\x1bOF", Key::Scroll(Scroll::End)),
            ("\x1b[4~", Key::Scroll(Scroll::End)),
            ("q", Key::Close),
            ("\x03", Key::Interrupt),
        ] {
            assert_eq!(press(bytes), [key], "{bytes:?}");
        }
    }

    #[test]
    fn a_sequence_can_arrive_in_pieces() {
        let mut keys = Keys::default();
        for piece in ["\x1b", "[", "1", ";", "2"] {
            assert_eq!(keys.read(piece.as_bytes()), [], "{piece:?}");
        }
        assert_eq!(keys.read(b"Aq"), [Key::Scroll(Scroll::Up), Key::Close]);
    }

    #[test]
    fn what_is_pasted_is_no_key() {
        let mut keys = Keys::default();
        for piece in ["\x1b[200~git status\nq", "\x1b[A2 q", "\x1b[20", "1~"] {
            assert_eq!(keys.read(piece.as_bytes()), [], "{piece:?}");
        }
        assert_eq!(keys.read(b"q"), [Key::Close]);
        // Someone can always leave, also if the end of the paste is lost.
        assert_eq!(press("\x1b[200~q\x03"), [Key::Interrupt]);
    }

    #[test]
    fn what_means_nothing_does_nothing() {
        for bytes in [
            "x", "é", "\x1b[3~", "\x1b[200~", "\x1b[<0;3;1M", "\x1bOP", "\x1b",
        ] {
            assert_eq!(press(bytes), [], "{bytes:?}");
        }
        // The Escape key alone does not take away what is pressed next.
        assert_eq!(press("\x1bq"), [Key::Close]);
        assert_eq!(press("\x1b\x1b[B"), [Key::Scroll(Scroll::Down)]);
        let endless = format!("\x1b[{}q", "1".repeat(40));
        assert_eq!(press(&endless).last(), Some(&Key::Close));
    }
}

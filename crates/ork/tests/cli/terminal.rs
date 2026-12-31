//! A terminal for a program under test, with someone in front of it who reads and presses keys.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex};
use std::thread;

use rustix::fs::{Mode, OFlags, open};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{LocalModes, Termios, Winsize, tcgetattr, tcsetwinsize};

use crate::support::{Invocation, Run, Running, wait_until};

/// What a program does with the screen for as long as it shows pages.
const TAKEN: &str = "\x1b[?1049h";
const GIVEN_BACK: &str = "\x1b[?1049l";

/// Written by the test after the program has ended, so that nothing before it is missed.
const END: &str = "\x1b]end\x07";

pub(crate) struct Terminal {
    /// The side of the person.
    outer: File,
    /// The side of the program. While this is open, its modes can be read.
    inner: OwnedFd,
    before: Termios,
    written: Arc<Mutex<Vec<u8>>>,
    program: Option<Running>,
}

impl Terminal {
    /// Starts a program in a terminal with so many columns and lines.
    pub(crate) fn start(program: Invocation, size: (u16, u16)) -> Self {
        let outer = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)
            .expect("there is a pseudo-terminal, which the sandbox of an agent can forbid");
        grantpt(&outer).expect("the terminal can be used");
        unlockpt(&outer).expect("the terminal can be opened");
        let name = ptsname(&outer, Vec::new()).expect("the terminal has a name");
        let flags = OFlags::RDWR | OFlags::NOCTTY;
        let inner = open(name.as_c_str(), flags, Mode::empty()).expect("the terminal opens");
        let terminal = Self {
            before: tcgetattr(&inner).expect("it has modes"),
            outer: File::from(outer),
            inner,
            written: Arc::default(),
            program: None,
        };
        terminal.resize(size);
        let (mut source, written) = (terminal.dup_outer(), Arc::clone(&terminal.written));
        thread::spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(count @ 1..) = source.read(&mut buffer) {
                let mut written = written.lock().expect("nobody has panicked with it");
                written.extend(buffer.iter().take(count));
            }
        });
        let ends = [(); 2].map(|()| terminal.inner.try_clone().expect("it can be shared"));
        let [input, output] = ends;
        Self {
            // Ctrl-C ends the group of the program, and the test must not be in there.
            program: Some(program.between(input, output).in_own_group().start()),
            ..terminal
        }
    }

    fn dup_outer(&self) -> File {
        self.outer.try_clone().expect("it can be shared")
    }

    pub(crate) fn resize(&self, (ws_col, ws_row): (u16, u16)) {
        let size = Winsize {
            ws_row,
            ws_col,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        tcsetwinsize(&self.outer, size).expect("the size can change");
    }

    pub(crate) fn press(&self, keys: &str) {
        let pressed = self.dup_outer().write_all(keys.as_bytes());
        pressed.expect("the terminal takes keys");
    }

    pub(crate) fn id(&self) -> u32 {
        self.program.as_ref().expect("it is running").id()
    }

    /// Everything that the program has written so far.
    pub(crate) fn written(&self) -> String {
        let written = self.written.lock().expect("nobody has panicked with it");
        String::from_utf8_lossy(&written).into_owned()
    }

    /// The lines on the screen.
    pub(crate) fn screen(&self) -> Vec<String> {
        lines(&self.written())
    }

    /// Waits until these words are on the screen, and returns all of it.
    pub(crate) fn wait_for(&self, words: &str) -> String {
        let has_words = || self.screen().iter().any(|line| line.contains(words));
        wait_until(words, has_words);
        self.screen().join("\n")
    }

    /// True while pages are shown and the keys go to the program as they are.
    pub(crate) fn is_taken(&self) -> bool {
        let modes = tcgetattr(&self.inner).expect("it has modes");
        !modes.local_modes.contains(LocalModes::ICANON) && self.has_pages()
    }

    pub(crate) fn has_pages(&self) -> bool {
        let written = self.written();
        written.matches(TAKEN).count() > written.matches(GIVEN_BACK).count()
    }

    /// Waits for the end of the program. It must have left the terminal as it was.
    pub(crate) fn finish(mut self) -> (Run, String) {
        let run = self.program.take().expect("it is running").finish();
        wait_until("the last output", || !self.has_pages());
        let after = tcgetattr(&self.inner).expect("it has modes");
        assert_eq!(after.input_modes, self.before.input_modes);
        assert_eq!(after.output_modes, self.before.output_modes);
        assert_eq!(after.local_modes, self.before.local_modes);
        rustix::io::write(&self.inner, END.as_bytes()).expect("the terminal takes output");
        wait_until("the last output", || self.written().ends_with(END));
        let written = self.written();
        let written = written.trim_end_matches(END).to_owned();
        for (off, on) in [("\x1b[?25l", "\x1b[?25h"), ("\x1b[?7l", "\x1b[?7h")] {
            assert!(written.rfind(off) <= written.rfind(on), "{written:?}");
        }
        (run, written)
    }
}

/// Puts on a screen what a program has written that begins each line at its start.
fn lines(written: &str) -> Vec<String> {
    let (mut lines, mut current) = (vec![String::new()], 0);
    for part in written.split("\x1b[").skip(1) {
        let end = part.find(|it: char| it.is_ascii_alphabetic());
        let (command, text) = part.split_at(end.map_or(part.len(), |end| end + 1));
        if let Some(place) = command.strip_suffix('H') {
            let line = place.split(';').next().unwrap_or_default();
            current = line.parse::<usize>().map_or(0, |line| line - 1);
            lines.resize(lines.len().max(current + 1), String::new());
        }
        if command == "2J" {
            lines.iter_mut().for_each(String::clear);
        }
        if let Some(line) = lines.get_mut(current) {
            if command == "2K" {
                line.clear();
            }
            line.push_str(text);
        }
    }
    lines
}

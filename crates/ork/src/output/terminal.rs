//! A terminal as a whole, for pages that someone goes through. It is taken over, and given back on
//! every way out.

use std::fmt::Write as _;
use std::io::{self, IsTerminal, Write};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::{Errno, read};
use rustix::termios::{OptionalActions, Termios, tcgetattr, tcgetwinsize, tcsetattr};

use crate::view::Line;

/// The other screen, without a cursor. A line that is too long ends at the edge, and a paste comes
/// with marks around it.
const TAKE: &str = "\x1b[?1049h\x1b[?25l\x1b[?7l\x1b[?2004h";
const GIVE_BACK: &str = "\x1b[?2026l\x1b[0m\x1b[?2004l\x1b[?7h\x1b[?25h\x1b[?1049l";

/// What is between these two appears at once.
const BEGIN: &str = "\x1b[?2026h";
const END: &str = "\x1b[?2026l";

/// Gives the screen back when this process is killed, which it cannot notice itself. The end of the
/// input without a line says so. The shell that started this process sets the modes again by itself.
const WATCH: &str = "trap '' HUP INT QUIT TERM; read -r _ || printf %s \"$0\"";

/// For a terminal that does not say how large it is.
const USUAL_SIZE: (usize, usize) = (80, 24);

pub(crate) struct Terminal {
    /// As they were before.
    modes: Termios,
    watch: Option<Child>,
    shown: Vec<String>,
    size: (usize, usize),
    has_colours: bool,
}

impl Terminal {
    /// True if someone can go through pages here: both ends are a terminal that says when a key was
    /// pressed. On macOS, /dev/tty does not.
    #[expect(
        clippy::disallowed_methods,
        reason = "this module is where terminal capabilities are inspected"
    )]
    pub(crate) fn is_there() -> bool {
        let (stdin, stdout) = (io::stdin(), io::stdout());
        let mut keys = [PollFd::new(&stdin, PollFlags::IN)];
        let now = Timespec::default();
        stdin.is_terminal()
            && stdout.is_terminal()
            && poll(&mut keys, Some(&now)).is_ok()
            && keys
                .iter()
                .all(|it| !it.revents().contains(PollFlags::NVAL))
    }

    pub(crate) fn take(has_colours: bool) -> io::Result<Self> {
        let modes = tcgetattr(io::stdin())?;
        let mut raw = modes.clone();
        raw.make_raw();
        // From here on, this is dropped if something fails, and that gives the terminal back.
        let terminal = Self {
            modes,
            watch: watch().ok(),
            shown: Vec::new(),
            size: (0, 0),
            has_colours,
        };
        tcsetattr(io::stdin(), OptionalActions::Now, &raw)?;
        send(TAKE)?;
        Ok(terminal)
    }

    /// Its columns and lines at the moment.
    #[expect(
        clippy::disallowed_methods,
        reason = "this module is where terminal capabilities are inspected"
    )]
    pub(crate) fn size() -> (usize, usize) {
        match tcgetwinsize(io::stdout()) {
            Ok(size) if size.ws_col > 0 && size.ws_row > 0 => {
                (size.ws_col.into(), size.ws_row.into())
            }
            _ => USUAL_SIZE,
        }
    }

    /// Writes the lines of a screen that are not there yet.
    pub(crate) fn draw(&mut self, lines: &[Line], size: (usize, usize)) -> io::Result<()> {
        let mut news = String::new();
        if size != self.size {
            self.size = size;
            self.shown.clear();
            news.push_str("\x1b[2J");
        }
        let lines: Vec<_> = lines.iter().map(|it| it.encode(self.has_colours)).collect();
        for (number, line) in (0..).zip(&lines) {
            if self.shown.get(number) != Some(line) {
                // Cleared first: after a line that ends at the edge, that would take its last letter.
                let _ = write!(news, "\x1b[{};1H\x1b[2K{line}", number + 1);
            }
        }
        self.shown = lines;
        if news.is_empty() {
            return Ok(());
        }
        send(&format!("{BEGIN}{news}{END}"))
    }

    /// What someone has pressed, after waiting for so long at most. None if the terminal is gone.
    pub(crate) fn read(patience: Duration) -> io::Result<Option<Vec<u8>>> {
        let stdin = io::stdin();
        let mut keys = [PollFd::new(&stdin, PollFlags::IN)];
        let patience = Timespec {
            tv_sec: 0,
            tv_nsec: patience.subsec_nanos().into(),
        };
        let mut buffer = [0; 1024];
        let count = match poll(&mut keys, Some(&patience)) {
            Ok(0) => return Ok(Some(Vec::new())),
            Ok(_) => read(&stdin, &mut buffer),
            Err(error) => Err(error),
        };
        match count {
            Ok(0) | Err(Errno::IO) => Ok(None),
            Ok(count) => Ok(buffer.get(..count).map(<[u8]>::to_vec)),
            Err(Errno::INTR | Errno::AGAIN) => Ok(Some(Vec::new())),
            Err(error) => Err(error.into()),
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = send(GIVE_BACK);
        // What was pressed and not read yet was not meant for the shell.
        let _ = tcsetattr(io::stdin(), OptionalActions::Flush, &self.modes);
        if let Some(mut watch) = self.watch.take() {
            let told = watch.stdin.take().map(|mut it| it.write_all(b"\n"));
            let _ = told.and_then(Result::ok).map(|()| watch.wait());
        }
    }
}

fn watch() -> io::Result<Child> {
    Command::new("/bin/sh")
        .args(["-c", WATCH, GIVE_BACK])
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
}

#[expect(
    clippy::disallowed_methods,
    reason = "this module is where pages reach the terminal"
)]
fn send(text: &str) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(text.as_bytes())?;
    stdout.flush()
}

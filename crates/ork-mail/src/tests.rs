//! Concurrent pruning and retry limits of the mail store.

use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;
use std::{fs, io, thread};

use super::{ATTEMPTS, KEPT, Letter, Mail, MailError, ORK, USER, write_in};

static NEXT: AtomicU32 = AtomicU32::new(0);

struct Directory(PathBuf);

impl Directory {
    fn new() -> Self {
        let name = format!(
            "ork-mail-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct StopOnDrop<'a>(&'a AtomicBool, bool);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        if !self.1 {
            self.0.store(true, Ordering::Relaxed);
        }
    }
}

fn repeat_until(done: &AtomicBool, action: impl Fn()) {
    while !done.load(Ordering::Relaxed) {
        action();
    }
}

fn run_worker(done: &AtomicBool, worker: usize, work: impl Fn(usize)) {
    let mut guard = StopOnDrop(done, false);
    work(worker);
    guard.1 = true;
}

fn race(clear: impl Fn() + Sync, work: impl Fn(usize) + Sync) {
    let done = &AtomicBool::new(false);
    let clear = &clear;
    let work = &work;
    thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(move || repeat_until(done, clear));
        }
        let workers: Vec<_> = (0..3)
            .map(|worker| scope.spawn(move || run_worker(done, worker, work)))
            .collect();
        let results: Vec<_> = workers
            .into_iter()
            .map(thread::ScopedJoinHandle::join)
            .collect();
        done.store(true, Ordering::Relaxed);
        for result in results {
            result.unwrap();
        }
    });
}

#[test]
fn sending_while_empty_mailboxes_are_cleared_loses_no_message() {
    let home = Directory::new();
    let mail = Mail::new(&home.0);
    let letter = Letter {
        from: "sender",
        harness: Some("codex"),
        text: "hello",
        is_quiet: false,
        to_project: false,
    };
    race(
        || mail.prune(KEPT * 2),
        |_| {
            for _ in 0..40 {
                mail.send("to", letter, Duration::from_secs(1)).unwrap();
            }
        },
    );
}

#[test]
fn leaving_a_message_while_empty_directories_are_cleared_succeeds() {
    let home = Directory::new();
    let mail = Mail::new(&home.0);
    let now = Duration::from_secs(10);
    race(
        || {
            let _ = mail.take_over().count();
            mail.prune(now);
        },
        |worker| {
            for step in 0..250 {
                mail.leave("to", &format!("{worker:x}{step:x}")).unwrap();
            }
        },
    );
}

#[test]
fn reading_while_empty_directories_are_cleared_succeeds() {
    let home = Directory::new();
    let mail = Mail::new(&home.0);
    let letter = Letter {
        from: "sender",
        harness: Some("codex"),
        text: "hello",
        is_quiet: true,
        to_project: false,
    };
    race(
        || mail.prune(KEPT * 2),
        |worker| {
            let mailbox = format!("to-{worker}");
            for step in 0..25 {
                let sent = mail.send(&mailbox, letter, Duration::from_secs(1)).unwrap();
                if step % 2 == 0 {
                    mail.take(&mailbox, 0, |_| true).unwrap();
                } else {
                    mail.acknowledge(&mailbox, &sent.id).unwrap();
                }
            }
        },
    );
}

#[test]
fn clear_errors_are_retried_and_an_error_that_stays_is_reported() {
    let home = Directory::new();
    let box_path = home.0.join("box");
    for kind in [io::ErrorKind::NotFound, io::ErrorKind::InvalidInput] {
        let mut tries = 0;
        let recovered = write_in(&box_path, || {
            tries += 1;
            if tries < 3 {
                Err(kind.into())
            } else {
                Ok(tries)
            }
        });
        assert_eq!(recovered.unwrap(), 3);

        let mut tries = 0;
        let error = write_in::<()>(&box_path, || {
            tries += 1;
            Err(kind.into())
        })
        .unwrap_err();
        assert_eq!((tries, error.kind()), (ATTEMPTS, kind));
    }

    let mut tries = 0;
    let error = write_in::<()>(&box_path, || {
        tries += 1;
        Err(io::ErrorKind::PermissionDenied.into())
    })
    .unwrap_err();
    assert_eq!((tries, error.kind()), (1, io::ErrorKind::PermissionDenied));

    fs::create_dir_all(home.0.join("mail")).unwrap();
    symlink("/dev/fd", home.0.join("mail/to")).unwrap();
    let letter = Letter {
        from: "sender",
        harness: Some("codex"),
        text: "hello",
        is_quiet: false,
        to_project: false,
    };
    let failed = Mail::new(&home.0).send("to", letter, Duration::from_secs(1));
    assert!(matches!(failed, Err(MailError::Store(_))), "{failed:?}");
}

#[test]
fn unreported_direct_messages_are_claimed_at_most_once_across_threads() {
    let home = Directory::new();
    let mail = Mail::new(&home.0);
    let now = Duration::from_secs(10);
    let send = |from: &str, harness: Option<&str>, text: &str, to_project: bool| {
        let letter = Letter {
            from,
            harness,
            text,
            is_quiet: false,
            to_project,
        };
        mail.send("ended", letter, now).unwrap()
    };
    let direct_a = send("sender-a", Some("codex"), "first", false);
    let direct_b = send("sender-a", Some("codex"), "second", false);
    send("closed-sender", Some("codex"), "closed", false);
    send("sender-a", Some("codex"), "broadcast", true);
    send(USER, None, "from user", false);
    send(ORK, None, "from ork", false);

    let claimed = thread::scope(|scope| {
        let handles: Vec<_> = (0..6)
            .map(|_| {
                scope.spawn(|| {
                    mail.claim_unreported("ended", |from| from == "sender-a")
                        .unwrap()
                })
            })
            .collect();
        let mut all = Vec::new();
        for handle in handles {
            all.extend(handle.join().unwrap());
        }
        all
    });
    let ids: Vec<_> = claimed.iter().map(|it| it.id.as_str()).collect();
    assert_eq!(ids, [direct_a.id.as_str(), direct_b.id.as_str()]);
    assert_eq!(mail.unread("ended").unwrap().len(), 6);

    // Pruning after `KEPT` removes expired `reported/` markers and empty mailboxes too.
    mail.prune(now + KEPT + Duration::from_secs(1));
    assert!(!home.0.join("mail/ended").exists());
}

#[test]
fn hand_over_preserves_both_messages_even_when_ids_collide_in_the_same_millisecond() {
    let home = Directory::new();
    let mail = Mail::new(&home.0);
    let same_ms = Duration::from_millis(5_000);
    let letter = |text| Letter {
        from: "sender",
        harness: Some("codex"),
        text,
        is_quiet: false,
        to_project: false,
    };
    mail.send("old", letter("written to old"), same_ms).unwrap();
    mail.send("new", letter("written to new"), same_ms).unwrap();
    mail.hand_over("old", "new").unwrap();
    let unread = mail.unread("new").unwrap();
    let texts: Vec<_> = unread.iter().map(|it| it.text.as_str()).collect();
    assert_eq!(texts, ["written to new", "written to old"]);
    assert!(!home.0.join("mail/old").exists());
}

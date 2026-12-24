//! Concurrent pruning and retry limits of the mail store.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::Barrier;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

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
                    mail.take(&mailbox, 0, |_| true).unwrap().commit();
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
fn unreported_direct_messages_commit_only_once_stored_and_deliver_once_across_threads() {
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

    // If storing the notice fails (`deliver` returns false), the messages stay unreported.
    let mut failed_calls = 0;
    mail.report_unreported(
        "ended",
        |from| from == "sender-a",
        |_, _| {
            failed_calls += 1;
            false
        },
    )
    .unwrap();
    assert_eq!(failed_calls, 1);

    // Across concurrent callers, only one stores and commits the report.
    let barrier = Barrier::new(6);
    let deliveries = AtomicUsize::new(0);
    let run_one = || {
        let mut mine = Vec::new();
        barrier.wait();
        mail.report_unreported(
            "ended",
            |from| from == "sender-a",
            |_, messages| {
                thread::sleep(Duration::from_millis(10));
                let notice = Letter {
                    from: ORK,
                    harness: None,
                    text: "ended notice",
                    is_quiet: false,
                    to_project: false,
                };
                mail.send("sender-a", notice, now).unwrap();
                deliveries.fetch_add(1, Ordering::Relaxed);
                mine = messages.iter().map(|it| it.id.clone()).collect();
                true
            },
        )
        .unwrap();
        mine
    };
    let captured = thread::scope(|scope| {
        let handles: Vec<_> = (0..6).map(|_| scope.spawn(run_one)).collect();
        let mut all = Vec::new();
        for handle in handles {
            all.extend(handle.join().unwrap());
        }
        all
    });
    assert_eq!(deliveries.load(Ordering::Relaxed), 1);
    assert_eq!(mail.unread("sender-a").unwrap().len(), 1);
    assert_eq!(captured, [direct_a.id, direct_b.id]);
    assert_eq!(mail.unread("ended").unwrap().len(), 6);

    // Pruning after `KEPT` removes expired `reported/` markers and empty mailboxes too.
    mail.prune(now + KEPT + Duration::from_secs(1));
    assert!(!home.0.join("mail/ended").exists());
}

#[test]
fn hand_over_preserves_both_messages_and_renumbers_wake_markers() {
    let home = Directory::new();
    let mail = Mail::new(&home.0);
    let same_ms = Duration::from_secs(5);
    let letter = |text| Letter {
        from: "sender",
        harness: Some("codex"),
        text,
        is_quiet: false,
        to_project: false,
    };
    let in_old = mail.send("old", letter("written to old"), same_ms).unwrap();
    let in_new = mail.send("new", letter("written to new"), same_ms).unwrap();
    assert_eq!(in_old.id, in_new.id);
    mail.leave("old", &in_old.id).unwrap();
    mail.acknowledge("new", &in_new.id).unwrap();

    let map = mail.hand_over("old", "new").unwrap();
    let new_id = map.get(&in_old.id).cloned().unwrap();
    assert_ne!(new_id, in_old.id);
    // A second process checking `hand_over` after `old` is already gone still learns the new id.
    assert_eq!(mail.hand_over("old", "new").unwrap(), map);

    let pending: Vec<_> = mail.take_over().collect();
    assert_eq!(pending.len(), 1);
    assert_eq!(
        (pending[0].0.as_str(), pending[0].1.id.as_str()),
        ("new", new_id.as_str())
    );
    assert_eq!(pending[0].1.text, "written to old");
    assert!(!home.0.join("mail/old").exists());

    mail.prune(same_ms + KEPT + Duration::from_secs(1));
    assert!(!home.0.join("mail/new").exists());
}

#[test]
fn concurrent_handovers_with_colliding_ids_deliver_once_and_recover_interrupted_links() {
    let home = Directory::new();
    let mail = Mail::new(&home.0);
    let letter = |text| Letter {
        from: "sender",
        harness: Some("codex"),
        text,
        is_quiet: false,
        to_project: false,
    };
    for round in 0..25_u64 {
        check_concurrent_handover_round(&mail, round);
    }

    // Simulate a crash right after `hard_link` into `crash-new` before `crash-old` unlinked its file.
    let kept = mail
        .send(
            "crash-old",
            letter("survived crash"),
            Duration::from_secs(20),
        )
        .unwrap();
    fs::create_dir_all(home.0.join("mail/crash-new")).unwrap();
    fs::hard_link(
        home.0.join(format!("mail/crash-old/{}.json", kept.id)),
        home.0.join(format!("mail/crash-new/{}.json", kept.id)),
    )
    .unwrap();
    mail.hand_over("crash-old", "crash-new").unwrap();
    assert_eq!(mail.unread("crash-new").unwrap().len(), 1);
    assert!(!home.0.join("mail/crash-old").exists());
}

fn check_concurrent_handover_round(mail: &Mail, round: u64) {
    let letter = |text| Letter {
        from: "sender",
        harness: Some("codex"),
        text,
        is_quiet: false,
        to_project: false,
    };
    let old_box = format!("old-{round}");
    let new_box = format!("new-{round}");
    let at = Duration::from_millis(9_001 + round * 10);
    mail.send(&old_box, letter("from old"), at).unwrap();
    mail.send(&new_box, letter("from new"), at).unwrap();
    let barrier = Barrier::new(6);
    thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                barrier.wait();
                mail.hand_over(&old_box, &new_box).unwrap();
            });
        }
    });
    let unread = mail.unread(&new_box).unwrap();
    let texts: Vec<_> = unread.iter().map(|it| it.text.as_str()).collect();
    assert_eq!(texts, ["from new", "from old"], "round {round}");
}

#[test]
fn hand_over_never_overwrites_messages_arriving_in_the_new_mailbox_at_the_same_moment() {
    let home = Directory::new();
    let mail = Mail::new(&home.0);
    for round in 0..30_u64 {
        check_arriving_handover_round(&mail, round);
    }
}

fn send_batch(mail: &Mail, mailbox: &str, from: &str, prefix: &str, base: u64) {
    for offset in 0..6_u64 {
        let text = format!("{prefix}-{offset}");
        let letter = Letter {
            from,
            harness: Some("codex"),
            text: &text,
            is_quiet: true,
            to_project: false,
        };
        mail.send(mailbox, letter, Duration::from_millis(base + offset))
            .unwrap();
    }
}

fn check_arriving_handover_round(mail: &Mail, round: u64) {
    let old_box = format!("arrive-old-{round}");
    let new_box = format!("arrive-new-{round}");
    let base = 40_001 + round * 20;
    send_batch(mail, &old_box, "a", "old", base);
    let barrier = Barrier::new(2);
    thread::scope(|scope| {
        scope.spawn(|| {
            barrier.wait();
            mail.hand_over(&old_box, &new_box).unwrap();
        });
        scope.spawn(|| {
            barrier.wait();
            send_batch(mail, &new_box, "b", "new", base);
        });
    });
    let mut texts: Vec<_> = mail
        .unread(&new_box)
        .unwrap()
        .into_iter()
        .map(|it| it.text)
        .collect();
    texts.sort();
    assert_eq!(texts.len(), 12, "round {round}: {texts:?}");
}

#[test]
fn held_mailbox_locks_time_out_after_200ms_instead_of_blocking_forever() {
    let home = Directory::new();
    let mail = Mail::new(&home.0);
    let letter = Letter {
        from: "sender-a",
        harness: Some("codex"),
        text: "locked message",
        is_quiet: false,
        to_project: false,
    };
    mail.send("locked-box", letter, Duration::from_secs(1))
        .unwrap();

    let held = File::open(home.0.join("mail/locked-box")).unwrap();
    held.lock().unwrap();

    let start = Instant::now();
    let handover_err = mail.hand_over("locked-box", "dest-box").unwrap_err();
    assert_eq!(handover_err.kind(), io::ErrorKind::WouldBlock);
    assert!(start.elapsed() >= Duration::from_millis(180));
    assert!(start.elapsed() < Duration::from_millis(900));

    let report_start = Instant::now();
    let report_err = mail
        .report_unreported("locked-box", |_| true, |_, _| true)
        .unwrap_err();
    assert_eq!(report_err.kind(), io::ErrorKind::WouldBlock);
    assert!(report_start.elapsed() >= Duration::from_millis(180));
    assert!(report_start.elapsed() < Duration::from_millis(900));

    drop(held);
    mail.hand_over("locked-box", "dest-box").unwrap();
    assert_eq!(mail.unread("dest-box").unwrap().len(), 1);
}

//! Unique message numbers without locks, and transactional `Taken` delivery.

#![expect(
    clippy::expect_used,
    reason = "test assertions and fixture setup panic on failure"
)]

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Barrier;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use std::{fs, thread};

use ork_mail::{Letter, Mail, Message};

static NEXT: AtomicU32 = AtomicU32::new(0);

struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ork-mail-unique-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).expect("temp dir created");
        Self(dir)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn letter(text: &str) -> Letter<'_> {
    Letter {
        from: "sender",
        harness: Some("codex"),
        text,
        is_quiet: true,
        to_project: false,
    }
}

#[test]
fn marking_never_replaces_an_existing_read_file_and_delayed_ack_keeps_distinct_messages() {
    let home = Home::new();
    let mail = Mail::new(&home.0);
    let at = Duration::from_millis(5_000);

    let first = mail.send("box", letter("first"), at).unwrap();
    assert_eq!(first.id, format!("{:x}", 5_000));
    assert!(mail.acknowledge("box", &first.id).unwrap());

    let clashing = Message {
        id: first.id.clone(),
        from: "other".into(),
        harness: Some("codex".into()),
        text: "clashing".into(),
        sent: 5,
        is_quiet: true,
        to_project: false,
        needs_no_answer: false,
    };
    let unread_clash = home.0.join("mail/box").join(format!("{}.json", first.id));
    fs::write(&unread_clash, serde_json::to_vec(&clashing).unwrap()).unwrap();

    assert!(mail.acknowledge("box", &first.id).unwrap());
    let read_path = home
        .0
        .join("mail/box/read")
        .join(format!("{}.json", first.id));
    let kept: Message = serde_json::from_slice(&fs::read(&read_path).unwrap()).unwrap();
    assert_eq!(kept.text, "first");
    assert!(unread_clash.exists());
    fs::remove_file(&unread_clash).unwrap();

    let second = mail.send("box", letter("second"), at).unwrap();
    assert_eq!(second.id, format!("{:x}", 5_001));
}

#[test]
fn concurrent_sends_takes_and_acknowledgements_at_one_millisecond_never_reuse_an_id() {
    let home = Home::new();
    let mail = Mail::new(&home.0);
    for round in 0..25_u64 {
        check_race_round(&home, &mail, round);
    }
}

fn check_race_round(home: &Home, mail: &Mail, round: u64) {
    let box_name = format!("race-{round}");
    let base_ms = 80_000 + round * 100;
    let same_ms = Duration::from_millis(base_ms);
    let barrier = Barrier::new(8);
    let sent_ids = run_contenders(mail, &box_name, base_ms, same_ms, &barrier);

    let rest = mail.take(&box_name, 0, |_| true).expect("take ok").commit();
    assert!(
        rest.iter()
            .all(|m| m.id.chars().all(|c| c.is_ascii_hexdigit()))
    );

    let unique_ids: BTreeSet<_> = sent_ids.iter().map(|(id, _)| id.clone()).collect();
    assert_eq!(unique_ids.len(), 6, "round {round}: {sent_ids:?}");

    let read_dir = home.0.join("mail").join(&box_name).join("read");
    let mut stored_texts: Vec<String> = sent_ids
        .iter()
        .map(|(id, _)| {
            let bytes = fs::read(read_dir.join(format!("{id}.json"))).expect("read entry exists");
            serde_json::from_slice::<Message>(&bytes)
                .expect("valid JSON")
                .text
        })
        .collect();
    stored_texts.sort();
    assert_eq!(
        stored_texts,
        ["msg-0", "msg-1", "msg-2", "msg-3", "msg-4", "msg-5"],
        "round {round}"
    );
}

fn run_contenders(
    mail: &Mail,
    box_name: &str,
    base_ms: u64,
    same_ms: Duration,
    barrier: &Barrier,
) -> Vec<(String, String)> {
    thread::scope(|scope| {
        let senders: Vec<_> = (0..6)
            .map(|index| scope.spawn(move || send_one(mail, box_name, index, same_ms, barrier)))
            .collect();
        let taker = scope.spawn(|| drain_some(mail, box_name, barrier));
        let acker = scope.spawn(|| ack_range(mail, box_name, base_ms, barrier));
        taker.join().expect("taker thread");
        acker.join().expect("acker thread");
        senders
            .into_iter()
            .map(|h| h.join().expect("sender thread"))
            .collect()
    })
}

fn send_one(
    mail: &Mail,
    box_name: &str,
    index: usize,
    same_ms: Duration,
    barrier: &Barrier,
) -> (String, String) {
    let text = format!("msg-{index}");
    barrier.wait();
    let msg = mail
        .send(box_name, letter(&text), same_ms)
        .expect("send ok");
    (msg.id, text)
}

fn drain_some(mail: &Mail, box_name: &str, barrier: &Barrier) {
    barrier.wait();
    for _ in 0..8 {
        mail.take(box_name, 0, |_| true).expect("take ok").commit();
    }
}

fn ack_range(mail: &Mail, box_name: &str, base_ms: u64, barrier: &Barrier) {
    barrier.wait();
    for offset in 0..6_u64 {
        let _ = mail
            .acknowledge(box_name, &format!("{:x}", base_ms + offset))
            .expect("ack ok");
    }
}

#[test]
fn dropping_taken_restores_unread_and_second_mark_failure_still_hands_out_the_first() {
    let home = Home::new();
    let mail = Mail::new(&home.0);
    let at = Duration::from_secs(10);

    let first = mail.send("box", letter("first"), at).unwrap();
    let second = mail.send("box", letter("second"), at).unwrap();

    {
        let taken = mail.take("box", 0, |_| true).unwrap();
        assert_eq!(taken.len(), 2);
        assert_eq!(mail.unread("box").unwrap(), [] as [Message; 0]);
    }
    let restored = mail.unread("box").unwrap();
    assert_eq!(restored.len(), 2);
    assert_eq!((&restored[0].id, &restored[1].id), (&first.id, &second.id));
    assert!(!home.0.join("mail/box/read").exists());

    let box_dir = home.0.join("mail/box");
    fs::create_dir_all(box_dir.join("sub")).unwrap();
    let broken = Message {
        id: "sub/broken".into(),
        from: "sender".into(),
        harness: Some("codex".into()),
        text: "second broken".into(),
        sent: 10,
        is_quiet: true,
        to_project: false,
        needs_no_answer: false,
    };
    let broken_bytes = serde_json::to_vec(&broken).unwrap();
    fs::write(box_dir.join(format!("{}.json", second.id)), &broken_bytes).unwrap();
    fs::write(box_dir.join("sub/broken.json"), &broken_bytes).unwrap();

    let partial = mail.take("box", 0, |_| true).unwrap().commit();
    assert_eq!(partial.len(), 1);
    assert_eq!(partial[0].text, "first");
}

#[test]
fn only_the_caller_that_linked_removes_the_other_end_during_restore() {
    let home = Home::new();
    let mail = Mail::new(&home.0);
    let sent = mail
        .send("box", letter("survive restore"), Duration::from_secs(20))
        .unwrap();
    let taken = mail.take("box", 0, |_| true).unwrap().commit();
    assert_eq!(taken.len(), 1);

    // Pause mid-restore right after linking the message back into the unread directory.
    let unread_file = home.0.join("mail/box").join(format!("{}.json", sent.id));
    let read_file = home
        .0
        .join("mail/box/read")
        .join(format!("{}.json", sent.id));
    fs::hard_link(&read_file, &unread_file).unwrap();

    // Concurrent lookups and marks while both hard links exist must leave `unread_file` intact.
    assert_eq!(mail.unread("box").unwrap(), [] as [Message; 0]);
    assert_eq!(mail.take("box", 0, |_| true).unwrap().len(), 0);
    assert!(mail.acknowledge("box", &sent.id).unwrap());
    assert!(unread_file.exists());

    // Once restore completes by removing its `read/` end, the unread message is still there.
    fs::remove_file(&read_file).unwrap();
    let after = mail.unread("box").unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].text, "survive restore");

    // Concurrent uncommitted takes (each rolling back via restore) + unread lookups never lose mail.
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| drop_takes_repeatedly(&mail));
        }
        scope.spawn(|| observe_unread_repeatedly(&mail));
    });
    let final_unread = mail.unread("box").unwrap();
    assert_eq!(final_unread.len(), 1);
    assert_eq!(final_unread[0].id, sent.id);
}

fn drop_takes_repeatedly(mail: &Mail) {
    for _ in 0..200 {
        drop(mail.take("box", 0, |_| true).expect("take ok"));
    }
}

fn observe_unread_repeatedly(mail: &Mail) {
    for _ in 0..200 {
        let _ = mail.unread("box").expect("unread ok");
    }
}

#[test]
fn held_mailbox_locks_time_out_after_200ms_or_an_earlier_deadline() {
    let home = Home::new();
    let mail = Mail::new(&home.0);
    let direct = Letter {
        is_quiet: false,
        ..letter("locked message")
    };
    mail.send("locked", direct, Duration::from_secs(1)).unwrap();
    let held = fs::File::open(home.0.join("mail/locked")).unwrap();
    held.lock().unwrap();

    let start = std::time::Instant::now();
    assert_eq!(
        mail.hand_over("locked", "next", None).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(start.elapsed() >= Duration::from_millis(180));
    assert!(start.elapsed() < Duration::from_millis(900));

    let start = std::time::Instant::now();
    assert_eq!(
        mail.report_unreported("locked", None, |_| true, |_, _| true)
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(start.elapsed() >= Duration::from_millis(180));
    assert!(start.elapsed() < Duration::from_millis(900));

    for check_handover in [true, false] {
        let start = std::time::Instant::now();
        let until = Some(start + Duration::from_millis(30));
        let err = if check_handover {
            mail.hand_over("locked", "next", until).unwrap_err()
        } else {
            mail.report_unreported("locked", until, |_| true, |_, _| true)
                .unwrap_err()
        };
        assert_eq!(err.kind(), std::io::ErrorKind::WouldBlock);
        assert!(start.elapsed() < Duration::from_millis(150));
    }

    drop(held);
    mail.hand_over("locked", "next", None).unwrap();
    assert_eq!(mail.unread("next").unwrap().len(), 1);
}

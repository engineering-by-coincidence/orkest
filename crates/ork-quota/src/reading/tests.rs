use super::{Exhausted, PaceNote, Pool, Reading, Window as ReadingWindow, pace, tenth};
use crate::Account;
use ork_harness::usage::{CreditPart, Credits, Window};

#[test]
fn pace_compares_quota_and_time_at_the_reading() {
    let mut window = Window {
        name: "daily".into(),
        minutes: Some(1440),
        left: 70.0,
        resets: Some(86400),
    };
    assert_eq!(pace(&window, 43200), Some(20.0));
    assert_eq!(pace(&window, 0), Some(-30.0));
    assert_eq!(pace(&window, 90000), Some(70.0));
    window.resets = Some(200_000);
    assert_eq!(pace(&window, 0), Some(-30.0));
    window.minutes = Some(300);
    assert_eq!(pace(&window, 0), None);
    window.minutes = Some(10080);
    window.resets = None;
    assert_eq!(pace(&window, 0), None);
}

#[test]
fn pace_and_window_left_serialize_with_at_most_one_decimal() {
    for tenths in -1000i32..=1000 {
        let value = tenth(f64::from(tenths) / 10.0 + 0.004);
        let encoded = serde_json::to_string(&value).unwrap();
        assert!(!encoded.starts_with("-0.0"), "{encoded}");
        if let Some((_, decimals)) = encoded.split_once('.') {
            assert!(decimals.len() <= 1, "{tenths} -> {encoded}");
        }
    }
}

#[test]
fn pace_notes_interpret_early_exhaustion_and_expiring_unused_quota() {
    let make = |left: f64, read: u64, resets: u64| {
        let allowance = Window {
            name: "weekly".into(),
            minutes: Some(10080),
            left,
            resets: Some(resets),
        };
        ReadingWindow {
            pace: pace(&allowance, read),
            allowance,
        }
    };
    let week = 604_800u64;
    assert_eq!(
        make(50.0, week / 10, week).pace_note(Some(week / 10), week / 10),
        Some(PaceNote::RunsOutEarly)
    );
    // Used-up windows say nothing about pace even when pace <= -10.
    assert_eq!(
        make(0.0, week / 2, week).pace_note(Some(week / 2), week / 2),
        None
    );
    // 15+ points above even use, but >= 1/5 of the week remains: nothing.
    let four_fifths = week * 4 / 5;
    assert_eq!(
        make(60.0, four_fifths, week).pace_note(Some(four_fifths), four_fifths),
        None
    );
    // Less than 1/5 of the week remains (90% elapsed), 55% left -> 45% used -> 50% unused.
    let nine_tenths = week * 9 / 10;
    assert_eq!(
        make(55.0, nine_tenths, week).pace_note(Some(nine_tenths), nine_tenths),
        Some(PaceNote::ExpiresUnused(50))
    );
    // 100% left near rollover projects 100% expiring unused.
    assert_eq!(
        make(100.0, nine_tenths, week).pace_note(Some(nine_tenths), nine_tenths),
        Some(PaceNote::ExpiresUnused(100))
    );
    // Less than 15 points above even use near rollover: nothing.
    assert_eq!(
        make(24.0, nine_tenths, week).pace_note(Some(nine_tenths), nine_tenths),
        None
    );
}

#[test]
fn unnamed_and_matching_named_pools_count_for_a_model() {
    let pool = |name: Option<&str>| Pool {
        name: name.map(str::to_owned),
        windows: Vec::new(),
    };
    assert!(pool(None).counts_for("claude-opus-4-6"));
    assert!(pool(None).counts_for(""));
    assert!(pool(Some("Fable")).counts_for("claude-fable-5"));
    assert!(!pool(Some("Fable")).counts_for("claude-opus-4-6"));
    assert!(!pool(Some("Fable")).counts_for(""));
    assert!(pool(Some("Gemini Models")).counts_for("gemini-4-carbon-high"));
    assert!(!pool(Some("Gemini Models")).counts_for("claude-sonnet-4-6"));
    assert!(pool(Some("Claude & GPT-OSS")).counts_for("claude-sonnet-4-6"));
    assert!(pool(Some("Claude & GPT-OSS")).counts_for("gpt-oss-120b-medium"));
    assert!(!pool(Some("Claude & GPT-OSS")).counts_for("gpt-6-sol"));
    assert!(pool(Some("GPT-5.3-Codex-Spark")).counts_for("gpt-5.3-codex-spark"));
    assert!(!pool(Some("GPT-5.3-Codex-Spark")).counts_for("gpt-6-sol"));
}

#[test]
fn used_up_checks_matching_pools_half_percent_threshold_and_resets() {
    let window = |name: &str, left: f64, resets: Option<u64>| ReadingWindow {
        allowance: Window {
            name: name.into(),
            minutes: Some(300),
            left,
            resets,
        },
        pace: None,
    };
    let mut reading = Reading {
        account: Account {
            harness: "codex".into(),
            account: "/u/.codex".into(),
            name: "Codex".into(),
            key_hash: None,
        },
        plan: None,
        read: Some(100),
        problem: None,
        pools: vec![
            Pool {
                name: None,
                windows: vec![window("5h", 0.5, Some(500))],
            },
            Pool {
                name: Some("Fable".into()),
                windows: vec![window("weekly", 0.0, Some(900))],
            },
        ],
        credits: None,
        banked_resets: None,
    };
    assert_eq!(reading.used_up("gpt-6-sol", 200), None);
    assert_eq!(
        reading.used_up("claude-fable-5", 200),
        Some(Exhausted {
            window: "Fable weekly".into(),
            resets: Some(900),
            has_credits: false,
        })
    );
    assert_eq!(reading.used_up("claude-fable-5", 900), None);

    reading.pools[0].windows[0].allowance.left = 0.4;
    reading.credits = Some(Credits {
        left: Some(12.5),
        ..Credits::default()
    });
    assert_eq!(
        reading.used_up("gpt-6-sol", 200),
        Some(Exhausted {
            window: "5h".into(),
            resets: Some(500),
            has_credits: true,
        })
    );
    reading.problem = Some("offline".into());
    assert!(reading.used_up("gpt-6-sol", 200).is_some());
    assert_eq!(reading.used_up("gpt-6-sol", 500), None);
    assert_eq!(reading.allowance_left_for("gpt-6-sol", 500, 3600), None);
    reading.pools[0].windows[0].allowance.left = 0.5;
    assert_eq!(reading.allowance_left_for("gpt-6-sol", 3699, 3600), Some(1));
    assert_eq!(reading.allowance_left_for("gpt-6-sol", 3700, 3600), None);
    assert_eq!(reading.allowance_left_for("gpt-6-sol", 99, 3600), None);
}

#[test]
fn kiro_is_used_up_only_when_bounded_credits_reach_zero() {
    let make = |left: Option<f64>, unlimited: bool, read: u64, resets: u64| Reading {
        account: Account {
            harness: "kiro".into(),
            account: "/u/.kiro".into(),
            name: "Kiro".into(),
            key_hash: None,
        },
        plan: None,
        read: Some(read),
        problem: None,
        pools: Vec::new(),
        credits: Some(Credits {
            left,
            unlimited,
            resets: Some(resets),
            ..Credits::default()
        }),
        banked_resets: None,
    };
    assert_eq!(make(Some(0.01), false, 100, 800).used_up("auto", 200), None);
    assert_eq!(make(None, true, 100, 800).used_up("auto", 200), None);
    assert_eq!(
        make(Some(0.0), false, 100, 800).used_up("auto", 200),
        Some(Exhausted {
            window: "credits".into(),
            resets: Some(800),
            has_credits: false,
        })
    );
    assert_eq!(make(Some(0.0), false, 100, 800).used_up("auto", 800), None);
    // Reset timestamp earlier today (at or before the reading) has not reset since the reading.
    assert!(
        make(Some(0.0), false, 900, 800)
            .used_up("auto", 950)
            .is_some()
    );
    assert!(
        make(Some(0.0), false, 800, 800)
            .used_up("auto", 850)
            .is_some()
    );
}

#[test]
fn model_slice_filters_pools_sorts_windows_and_omits_account_fields() {
    let win = |name: &str, minutes: u32, left: f64, resets: u64| ReadingWindow {
        allowance: Window {
            name: name.into(),
            minutes: Some(minutes),
            left,
            resets: Some(resets),
        },
        pace: Some(5.0),
    };
    let reading = Reading {
        account: Account {
            harness: "claude-code".into(),
            account: "/secret/home/.claude".into(),
            name: "Claude Code".into(),
            key_hash: None,
        },
        plan: Some("max".into()),
        read: Some(1_798_051_628),
        problem: None,
        pools: vec![
            Pool {
                name: None,
                windows: vec![
                    win("weekly", 10080, 37.0, 1_798_200_000),
                    win("5h", 300, 15.0, 1_798_060_000),
                ],
            },
            Pool {
                name: Some("Fable".into()),
                windows: vec![win("weekly", 10080, 80.0, 1_798_200_000)],
            },
            Pool {
                name: Some("Gemini Models".into()),
                windows: vec![win("5h", 300, 90.0, 1_798_060_000)],
            },
            Pool {
                name: Some("Claude & GPT-OSS".into()),
                windows: vec![win("5h", 300, 75.0, 1_798_060_000)],
            },
        ],
        credits: None,
        banked_resets: None,
    };

    let plain = reading.for_model(Some("gpt-6-sol")).unwrap();
    assert_eq!(
        serde_json::to_string(&plain).unwrap(),
        r#"{"read":1798051628,"windows":[{"name":"5h","minutes":300,"left":15.0,"resets":1798060000},{"name":"weekly","minutes":10080,"left":37.0,"resets":1798200_000}]}"#
            .replace('_', "")
    );

    let fable = reading.for_model(Some("claude-fable-5")).unwrap();
    assert_eq!(fable.windows.len(), 4);
    assert_eq!(fable.windows[0].name, "5h");
    assert_eq!(fable.windows[1].pool.as_deref(), Some("Claude & GPT-OSS"));
    assert_eq!(fable.windows[3].pool.as_deref(), Some("Fable"));

    let gemini = reading.for_model(Some("gemini-4-carbon-high")).unwrap();
    assert_eq!(gemini.windows.len(), 3);
    assert_eq!(gemini.windows[1].pool.as_deref(), Some("Gemini Models"));
}

#[test]
fn model_slice_requires_matching_windows_and_never_carries_credits() {
    let win = |name: &str, left: f64| ReadingWindow {
        allowance: Window {
            name: name.into(),
            minutes: Some(300),
            left,
            resets: Some(500),
        },
        pace: None,
    };
    let mut reading = Reading {
        account: Account {
            harness: "codex".into(),
            account: "/secret/home/.codex".into(),
            name: "Codex".into(),
            key_hash: None,
        },
        plan: Some("pro".into()),
        read: Some(100),
        problem: None,
        pools: Vec::new(),
        credits: Some(Credits {
            left: Some(18617.0),
            spent: Some(42.5),
            spent_month: Some(11.2),
            currency: Some("USD".into()),
            unlimited: false,
            resets: None,
            parts: vec![CreditPart {
                name: "Trial grant".into(),
                left: 500.0,
                expires: Some(900),
            }],
        }),
        banked_resets: Some(3),
    };
    assert_eq!(reading.for_model(None), None);

    reading.pools = vec![Pool {
        name: Some("GPT-5.3-Codex-Spark".into()),
        windows: vec![win("5h", 95.0)],
    }];
    assert_eq!(reading.for_model(Some("gpt-6-sol")), None);

    reading.pools.push(Pool {
        name: None,
        windows: vec![win("5h", 75.0)],
    });
    let encoded = serde_json::to_string(&reading.for_model(Some("gpt-6-sol")).unwrap()).unwrap();
    assert!(!encoded.contains("secret") && !encoded.contains("credits"));
    assert_eq!(
        encoded,
        r#"{"read":100,"windows":[{"name":"5h","minutes":300,"left":75.0,"resets":500}]}"#
    );
}

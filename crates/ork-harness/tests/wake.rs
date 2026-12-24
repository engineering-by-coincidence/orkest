use ork_harness::{Harness, Notice, Route, WakeError};

fn wake_antigravity(address: &str) -> Result<(), WakeError> {
    let route = Route::from([
        ("ANTIGRAVITY_LS_ADDRESS".to_owned(), address.to_owned()),
        ("ANTIGRAVITY_CSRF_TOKEN".to_owned(), "secret".to_owned()),
    ]);
    Harness::Antigravity.wake(
        &Notice {
            to: "session-1",
            home: None,
            route: &route,
            program: None,
            is_waiting: false,
            ork: "ork",
            from: "peer",
            text: "hello",
        },
        None,
    )
}

#[test]
fn antigravity_saves_no_executable_and_accepts_only_loopback_addresses() {
    assert_eq!(
        Harness::Antigravity.route_variables(),
        ["ANTIGRAVITY_LS_ADDRESS", "ANTIGRAVITY_CSRF_TOKEN"]
    );
    for valid in [
        "localhost:49152", "127.0.0.1:49152", "127.255.0.1:1", "[::1]:49152",
        "http://127.0.0.1:49152", "https://localhost:49152", "http://[::1]:8080",
    ] {
        assert!(
            matches!(wake_antigravity(valid), Err(WakeError::NoProgram("agy"))),
            "{valid}"
        );
    }
    for invalid in [
        "localhost", "127.0.0.1:0", "127.0.0.1:+80", "127.0.0.1:65536", "0.0.0.0:49152",
        "192.168.1.1:49152", "10.0.0.1:49152", "example.com:49152", "localhost.evil.com:49152",
        "http://localhost@evil.com:80", "http://127.0.0.1:8080/path", "::1:49152", "[::]:49152",
        "[::2]:49152",
    ] {
        let error = wake_antigravity(invalid).unwrap_err();
        assert!(matches!(error, WakeError::NotLocal), "{invalid}: {error}");
        assert!(error.is_final());
    }
}

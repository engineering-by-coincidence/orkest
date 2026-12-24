//! How setup asks Codex about hook trust.

use std::fs;

use super::Machine;

#[test]
fn trust_uses_the_same_home_selection_as_codex() {
    let machine = Machine::new();
    assert_eq!(machine.setup(&[]).code, Some(0));
    assert_eq!(machine.read("probes"), "unset\n");

    let usual = machine.path(".codex");
    let check = machine
        .prepare(&["--check"])
        .env("CODEX_HOME", &usual)
        .run();
    assert_eq!(check.code, Some(0), "{}", check.stdout);
    assert_eq!(
        machine.read("probes"),
        format!("unset\n{}\n", usual.display())
    );

    let other = machine.path("work-account");
    machine.write("work-account/servers.json", "{}");
    machine.write("probes", "");
    let setup = machine.prepare(&[]).env("CODEX_HOME", &other).run();
    assert_eq!(setup.code, Some(0), "{}", setup.stdout);
    assert_eq!(
        machine.read("probes"),
        format!("unset\n{}\n", other.display())
    );
}

#[test]
fn a_hook_that_codex_does_not_trust_is_reported() {
    let machine = Machine::new();
    let good = "trusted";
    for (status, problem) in [
        (&["untrusted"; 5][..], "until you trust it"),
        (&[good, good, good, good, "modified"], "until you trust it"),
        (&[good, good, good, good], "switched off"),
        (&["something new"; 5], "could not be asked"),
    ] {
        machine.codex(true, status);
        let (setup, check) = (machine.setup(&[]), machine.setup(&["--check"]));
        assert_eq!((setup.code, check.code), (Some(0), Some(1)), "{status:?}");
        for run in [setup, check] {
            assert!(run.stdout.contains(problem), "{status:?}: {}", run.stdout);
        }
    }
    fs::write(machine.sandbox.path("bin/codex"), "#!/bin/sh\nexit 1\n").unwrap();
    let check = machine.setup(&["--check"]).stdout;
    assert!(check.contains("could not be asked"), "{check}");
}

//! A replacement on disk leaves an MCP server in a running session on its old executable.

use std::os::unix::fs::MetadataExt;

use serde_json::{Value, json};

use super::Machine;

fn probes(machine: &Machine, current: u64) {
    let program = machine.ork.display();
    let old = format!("ftxt\ni{}\nn{program}", current + 1);
    let now = format!("ftxt\ni{current}\nn{program}");
    let lib = "ftxt\ni123\nn/usr/lib/dyld";
    let files = format!(
        r#"echo scanned >> "$HOME/scans"
[ "$*" = '-nP -a -d txt -c /^ork$/ -R -FpRfin' ] || exit 1
/bin/cat <<'FILES'
p10
R2
{old}
{lib}
p11
{now}
p12
ftxt
i42
n/other/ork
p13
{old}
p14
{old}
p15
{old}
p16
{old}
p17
{lib}
ftxt
n{program}
p18
{old}
{now}
p19
{old}
p20
{old}
p21
{old}
p21
{now}
p22
{old}
ftxt
n{program}
p23
{old} (deleted)
p24
{now} (deleted)
p25
{old} (deleted).bak
FILES"#
    );
    let args = format!(
        r#"[ "$*" = '-ww -p 10,13,14,15,16,19,20,23 -o pid=,args=' ] || exit 1
/bin/cat <<'ARGS'
   16 {program} mcp claude-code
   15 {program} mcp codex secret
   14 {program} mcp kiro
   13 {program} hook codex
   12 {program} mcp codex
   10 {program} mcp codex
   19 /other/ork mcp codex
   20 {program} mcp antigravity
   20 {program} mcp codex
   23 {program} mcp codex
ARGS"#
    );
    machine.sandbox.script("bin/lsof", &files);
    machine.sandbox.script("bin/ps", &args);
}

#[test]
fn only_a_check_reports_servers_running_the_replaced_program() {
    let machine = Machine::new();
    probes(&machine, machine.ork.metadata().unwrap().ino());
    assert_eq!(machine.setup(&[]).code, Some(0));
    assert!(!machine.path("scans").exists());

    let run = machine.setup(&["--check", "--json"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let report: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!(
        report["stale_servers"],
        json!([
            {"pid":10, "harness":"codex"},
            {"pid":16, "harness":"claude-code"},
            {"pid":23, "harness":"codex"}
        ])
    );
    let text = machine.setup(&["--check"]);
    assert_eq!(text.code, Some(0));
    for expected in ["codex (PID 10)", "claude-code (PID 16)", "when idle"] {
        assert!(text.stdout.contains(expected), "{}", text.stdout);
    }
    for output in [run.stdout, run.stderr, text.stdout, text.stderr] {
        assert!(!output.contains("secret"));
    }
    assert_eq!(machine.setup(&["--remove"]).code, Some(0));
    assert_eq!(machine.read("scans"), "scanned\nscanned\n");
}

#[test]
fn unavailable_or_failed_probes_do_not_change_the_report() {
    let machine = Machine::new();
    assert_eq!(machine.setup(&[]).code, Some(0));
    let check = || machine.setup(&["--check", "--json"]);
    let before = check();
    let program = machine.ork.display();
    let old = machine.ork.metadata().unwrap().ino() + 1;
    machine
        .sandbox
        .script("bin/lsof", &format!("echo 'p42\nftxt\ni{old}\nn{program}'"));
    for script in [
        None,
        Some(format!(
            "echo '42 {program} mcp codex'\necho secret >&2\nexit 1"
        )),
    ] {
        if let Some(script) = script {
            machine.sandbox.script("bin/ps", &script);
        }
        let after = check();
        assert_eq!(after.code, Some(0));
        assert_eq!(after.stdout, before.stdout);
        assert_eq!(after.stderr, before.stderr);
    }
}

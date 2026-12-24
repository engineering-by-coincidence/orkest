const test = require("node:test");
const assert = require("node:assert/strict");
const { execFileSync, spawnSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const Panel = require("../contents/ui/panel.js");
const Quota = require("../contents/ui/quota.js");

const NOW = 1_800_000_000;

test("buildCommand, nextQueuedMode and shouldRefreshOnOpen control polling", () => {
    assert.equal(Panel.buildCommand("/opt/my bin/ork's", "cached"), "'/opt/my bin/ork'\\''s' quota --json --cached");
    assert.equal(Panel.buildCommand("/usr/local/bin/ork", "due"), "'/usr/local/bin/ork' quota --json");
    assert.equal(Panel.buildCommand("/usr/local/bin/ork", "refresh"), "'/usr/local/bin/ork' quota --json --refresh");
    assert.equal(Panel.nextQueuedMode("due", "cached"), "due");
    assert.equal(Panel.nextQueuedMode("due", "refresh"), "refresh");
    assert.equal(Panel.shouldRefreshOnOpen(NOW - 30, [{ read: NOW - 500 }], NOW, 120), false);
    assert.equal(Panel.shouldRefreshOnOpen(NOW - 70, [{ read: NOW - 30 }], NOW, 120), false);
    assert.equal(Panel.shouldRefreshOnOpen(NOW - 70, [{ read: NOW - 180 }], NOW, 120), true);
});

test("shortNames handles single, multi-profile and colliding accounts", () => {
    assert.deepEqual(Quota.shortNames([{ harness: "claude-code", account: "/u/.claude", name: "Claude Code" }]), ["CL"]);
    const sample = [
        { harness: "claude-code", account: "/u/.claude", name: "Claude Code" },
        { harness: "claude-code", account: "/u/.claude-work", name: "Claude Code work" },
        { harness: "claude-code", account: "/u/.claude-west", name: "Claude Code west" },
        { harness: "codex", account: "/u/.codex", name: "Codex" },
        { harness: "antigravity", account: "/u/.gemini", name: "Antigravity" },
        { harness: "kiro", account: "/u/.kiro", name: "Kiro" },
        { harness: "opencode", account: "/u/.local/share/opencode", name: "OpenRouter" }
    ];
    assert.deepEqual(Quota.shortNames(sample), ["CD", "CW", "CW2", "CX", "AG", "KI", "OR"]);
});

test("parseReport formats balance parts, spend and banked resets", () => {
    const report = Quota.parseReport({
        accounts: [
            {
                harness: "kiro", account: "/u/.kiro", name: "Kiro", plan: "Pro", read: NOW, problem: null, pools: [],
                banked_resets: null,
                credits: {
                    left: 5079.64, spent: null, spent_month: null, currency: null, unlimited: false, resets: NOW + 86400,
                    parts: [
                        { name: "Used trial", left: 0, expires: NOW + 86400 },
                        { name: "Seasonal bonus", left: 4999.64, expires: NOW + 39 * 86400 + 600 },
                        { name: "Monthly plan", left: 80, expires: null }
                    ]
                }
            },
            {
                harness: "opencode", account: "/u/.local/share/opencode", name: "OpenRouter", plan: null, read: NOW,
                problem: null, pools: [], banked_resets: null,
                credits: { left: 37.75, spent: 12.25, spent_month: 3.4, currency: "USD", unlimited: false, resets: null, parts: [] }
            },
            {
                harness: "codex", account: "/u/.codex", name: "Codex", plan: "pro", read: NOW - 120, problem: "offline",
                credits: null, banked_resets: 2,
                pools: [{ name: null, windows: [{ name: "weekly", minutes: 10080, left: 55, resets: NOW + 86400, pace: 5 }] }]
            }
        ]
    }, NOW);
    assert.deepEqual(report.accounts[0].details, ["Seasonal bonus: 4999.64 left · expires in 39d", "Monthly plan: 80.00 left"]);
    assert.deepEqual(report.accounts[1].details, ["Spent: $3.40 this month · $12.25 total"]);
    assert.deepEqual(report.accounts[2].details, ["Banked resets: 2 available (last reported)"]);
});

test("levelFor and formatCredits follow thresholds and currencies", () => {
    assert.equal(Quota.levelFor(0, false), "out");
    assert.equal(Quota.levelFor(0, true), "awaiting");
    assert.equal(Quota.levelFor(19.9, false), "low");
    assert.equal(Quota.levelFor(20, false), "mid");
    assert.equal(Quota.levelFor(50, false), "ok");
    assert.deepEqual(
        Quota.formatCredits({ left: 37.75, currency: "USD", unlimited: false, resets: null }),
        { text: "$37.75", level: "ok", usable: true, resets: null }
    );
    assert.equal(Quota.formatCredits({ left: 1234.5, currency: null, unlimited: false, resets: 99 }).text, "1,234.5 cr");
    assert.equal(Quota.formatCredits({ left: 0, currency: null, unlimited: false, resets: null }).level, "out");
    assert.equal(Quota.formatCredits({ left: null, currency: null, unlimited: true, resets: null }).text, "∞ cr");
});

test("parseReport orders windows, computes pace notes and ranks pools", () => {
    const payload = JSON.stringify({
        accounts: [
            {
                harness: "antigravity", account: "/u/.gemini", name: "Antigravity", plan: null, read: NOW - 60,
                problem: null, credits: null,
                pools: [
                    { name: "Gemini Models", windows: [
                        { name: "weekly", minutes: 10080, left: 65, resets: NOW + 300_000, pace: 15 },
                        { name: "5h", minutes: 300, left: 90, resets: NOW + 7200, pace: null }
                    ] },
                    { name: "Claude & GPT-OSS", windows: [{ name: "weekly", minutes: 10080, left: 30, resets: NOW + 60_000, pace: 20 }] }
                ]
            },
            {
                harness: "claude-code", account: "/u/.claude", name: "Claude Code", plan: null, read: NOW - 60,
                problem: null, credits: null,
                pools: [
                    { name: null, windows: [{ name: "weekly", minutes: 10080, left: 40, resets: NOW + 500_000, pace: -15 }] },
                    { name: "Opus", windows: [{ name: "weekly", minutes: 10080, left: 85, resets: NOW + 500_000, pace: 30 }] }
                ]
            }
        ]
    });
    const report = Quota.parseReport(payload, NOW);
    assert.equal(report.accounts[0].windows[0].label, "Gemini 5-hour");
    assert.equal(report.accounts[0].reading, "65/30%");
    assert.equal(report.accounts[1].windows[0].paceNote, "Runs out early at this pace");
    assert.deepEqual(report.lanes.map((lane) => lane.label), ["Antigravity · Claude & GPT", "Antigravity · Gemini", "Claude Code"]);
});

test("used-up windows block shorter ones and switch Codex to credits, while passed resets wait", () => {
    const used = Quota.parseReport({
        accounts: [
            {
                harness: "claude-code", account: "/u/.claude", name: "Claude Code", plan: null, read: NOW, problem: null, credits: null,
                pools: [{ name: null, windows: [
                    { name: "5h", minutes: 300, left: 80, resets: NOW + 3600, pace: null },
                    { name: "weekly", minutes: 10080, left: 0, resets: NOW + 86400, pace: -50 }
                ] }]
            },
            {
                harness: "codex", account: "/u/.codex", name: "Codex", plan: "pro", read: NOW, problem: null,
                pools: [{ name: null, windows: [{ name: "weekly", minutes: 10080, left: 0, resets: NOW + 86400, pace: -50 }] }],
                credits: { left: 25.5, currency: null, unlimited: false, resets: null }
            }
        ]
    }, NOW);
    assert.equal(used.accounts[0].reading, "☠");
    assert.equal(used.accounts[0].windows[0].blockedBy, "wk");
    assert.equal(used.accounts[1].reading, "25.5 cr");
    assert.equal(used.lanes[0].status, "credits");

    const passed = Quota.parseReport({
        accounts: [{
            harness: "claude-code", account: "/u/.claude", name: "Claude Code", plan: null, read: NOW - 300, problem: null, credits: null,
            pools: [{ name: null, windows: [
                { name: "5h", minutes: 300, left: 60, resets: NOW + 3600, pace: null },
                { name: "weekly", minutes: 10080, left: 0, resets: NOW - 30, pace: -90 }
            ] }]
        }]
    }, NOW);
    assert.equal(passed.accounts[0].windows[1].awaitingRefresh, true);
    assert.equal(passed.accounts[0].windows[1].exhausted, false);
    assert.equal(passed.accounts[0].windows[0].blockedBy, null);
    assert.equal(passed.accounts[0].reading, "0%");
});

test("accounts with a problem keep old numbers marked stale, and invalid JSON throws", () => {
    const report = Quota.parseReport({
        accounts: [
            {
                harness: "codex", account: "/u/.codex", name: "Codex", plan: null, read: NOW - 180, problem: "offline", credits: null,
                pools: [{ name: null, windows: [{ name: "weekly", minutes: 10080, left: 55, resets: NOW + 86400, pace: 5 }] }]
            },
            { harness: "kiro", account: "/u/.kiro", name: "Kiro", plan: null, read: null, problem: "sign in", pools: [], credits: null }
        ]
    }, NOW);
    assert.equal(Panel.panelSummary(report.accounts, false), "CX 55% ! · KI —");
    assert.match(Panel.hoverDetails(report.accounts), /Codex: weekly 55% \(stale\)/);
    assert.throws(() => Quota.parseReport("not json", NOW));
    assert.throws(() => Quota.parseReport("{}", NOW));
});

test("plasma install.sh handles --check, --ork, idempotent update and --remove", () => {
    const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "ork-plasma-test-")));
    try {
        const fakeOrk = path.join(dir, "ork");
        fs.writeFileSync(fakeOrk, "#!/bin/sh\nexit 0\n", { mode: 0o755 });
        const xdg = path.join(dir, "share");
        const sibling = path.join(xdg, "plasma", "plasmoids", "other.widget");
        fs.mkdirSync(sibling, { recursive: true });
        const script = path.resolve(__dirname, "..", "install.sh");
        const run = (args) => execFileSync("sh", [script, ...args], {
            env: { ...process.env, HOME: dir, XDG_DATA_HOME: xdg },
            encoding: "utf8"
        });

        assert.match(run(["--check", "--ork", fakeOrk]), /would install/);
        const target = path.join(xdg, "plasma", "plasmoids", "ork.quota");
        assert.equal(fs.existsSync(target), false);

        assert.match(run(["--ork", fakeOrk]), /installed/);
        assert.equal(JSON.parse(fs.readFileSync(path.join(target, "metadata.json"), "utf8")).KPlugin.Id, "ork.quota");
        assert.equal(fs.existsSync(path.join(target, "contents", "ui", "panel.js")), true);
        assert.equal(fs.existsSync(path.join(target, "contents", "ui", "quota.js")), true);
        assert.match(fs.readFileSync(path.join(target, "contents", "ui", "main.qml"), "utf8"), new RegExp(fakeOrk));
        assert.equal(fs.existsSync(path.join(target, "tests")), false);
        assert.match(run(["--check", "--ork", fakeOrk]), /up to date/);
        assert.match(run(["--ork", fakeOrk]), /unchanged/);

        // Updating swaps the new directory beside the old one, leaving no staging directories.
        const secondOrk = path.join(dir, "ork2");
        fs.writeFileSync(secondOrk, "#!/bin/sh\nexit 0\n", { mode: 0o755 });
        fs.writeFileSync(path.join(target, "stale.txt"), "from-previous-install");
        assert.match(run(["--ork", secondOrk]), /installed/);
        assert.equal(fs.existsSync(path.join(target, "stale.txt")), false);
        assert.match(fs.readFileSync(path.join(target, "contents", "ui", "main.qml"), "utf8"), new RegExp(secondOrk));
        const entries = fs.readdirSync(path.dirname(target));
        assert.deepEqual(entries.sort(), ["ork.quota", "other.widget"]);

        assert.match(run(["--remove"]), /removed/);
        assert.equal(fs.existsSync(target), false);
        assert.equal(fs.existsSync(sibling), true);

        // Refuses symlinks and foreign widget directories across install, --check and --remove.
        const runRaw = (args) => spawnSync("sh", [script, ...args], {
            env: { ...process.env, HOME: dir, XDG_DATA_HOME: xdg },
            encoding: "utf8"
        });
        fs.writeFileSync(path.join(sibling, "keep.txt"), "safe");
        fs.symlinkSync(sibling, target);
        for (const args of [["--ork", fakeOrk], ["--check", "--ork", fakeOrk], ["--remove"]]) {
            const res = runRaw(args);
            assert.notEqual(res.status, 0);
            assert.match(res.stderr, /symbolic link/);
            assert.equal(fs.lstatSync(target).isSymbolicLink(), true);
            assert.equal(fs.existsSync(path.join(sibling, "keep.txt")), true);
        }
        fs.unlinkSync(target);

        fs.mkdirSync(target, { recursive: true });
        fs.writeFileSync(path.join(target, "metadata.json"), JSON.stringify({ KPlugin: { Id: "other.widget" } }));
        for (const args of [["--ork", fakeOrk], ["--check", "--ork", fakeOrk], ["--remove"]]) {
            const res = runRaw(args);
            assert.notEqual(res.status, 0);
            assert.match(res.stderr, /widget id/);
            assert.equal(JSON.parse(fs.readFileSync(path.join(target, "metadata.json"), "utf8")).KPlugin.Id, "other.widget");
        }
    } finally {
        fs.rmSync(dir, { recursive: true, force: true });
    }
});

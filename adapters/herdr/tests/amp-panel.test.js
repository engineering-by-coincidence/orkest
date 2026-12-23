// Integration tests for `ork-amp` (panel, floating desk, sub-agent tree, remote isolation,
// quota monitor, Kiro credit parts, Codex banked resets, OpenRouter spend, shared balances,
// and `usage-dock` role).

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, before, describe, it } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

import {
  collectElementTexts,
  createMockCx,
  getHerdrCalls,
  resetHerdrStubs,
  setChecking,
  setLayout,
} from "./helpers/herdr-stubs.js";

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const ADAPTER_DIR = path.resolve(TEST_DIR, "..");
const INSTALL_SH = path.join(ADAPTER_DIR, "install.sh");

describe("installed ork-amp panel, floating desk, quota monitor, and usage-dock role", () => {
  let tempRoot;
  let herdrHome;
  let fakeOrk;
  let OrkAmp;
  let OrkPlain;

  before(async () => {
    tempRoot = mkdtempSync(path.join(tmpdir(), "ork-herdr-amp-panel-"));
    herdrHome = path.join(tempRoot, "herdr-home");
    fakeOrk = path.join(tempRoot, "bin", "ork");
    execFileSync("mkdir", ["-p", path.dirname(fakeOrk)]);
    writeFileSync(fakeOrk, "#!/bin/sh\nexit 0\n");
    chmodSync(fakeOrk, 0o755);

    execFileSync("sh", [INSTALL_SH, "--ork", fakeOrk], {
      env: { ...process.env, HERDR_APP_HOME: herdrHome },
    });

    for (const rel of [
      "layouts/ork-amp.json",
      "layouts/ork-amp.svg",
      "themes/ork-amp-silver.json",
      "themes/ork-amp-subtle.json",
      "themes/ork-amp-amber.json",
      "mods/ork-amp/main.js",
    ]) {
      assert.equal(existsSync(path.join(herdrHome, rel)), true, `missing installed ${rel}`);
    }

    OrkAmp = (await import(pathToFileURL(path.join(herdrHome, "mods/ork-amp/main.js")).href))
      .default;
    OrkPlain = (await import(pathToFileURL(path.join(herdrHome, "mods/ork/main.js")).href))
      .default;
  });

  after(() => {
    if (tempRoot) rmSync(tempRoot, { recursive: true, force: true });
  });

  it("renders ork-amp panel, floating desk, sub-agent tree, quota monitor, remote isolation, and usage-dock", async () => {
    const nowSec = Math.floor(Date.now() / 1000);
    const sessionUuid = "11111111-2222-4333-8444-555555555555";
    const statusJson = {
      now: nowSec,
      sessions: [
        {
          name: "phobos-a1",
          harness: "claude-code",
          id: sessionUuid,
          account: "/home/u/.claude",
          model: "claude-sonnet-4-6",
          effort: "high",
          directory: "/work/app",
          worktree: "/work/app",
          project: "/work/app",
          branch: "feat/herdr-amp",
          state: "working",
          since: nowSec - 30,
          started: nowSec - 400,
          asking: { main: nowSec - 8 },
          agents: [{ id: "sub-1", kind: "Explore", since: nowSec - 15 }],
          focus: "Polishing https://github.com/org/app/pull/42",
        },
      ],
      runs: [
        {
          id: 7,
          kind: "run",
          harness: "codex",
          model: "gpt-6-astra",
          effort: "high",
          directory: "/work/app",
          caller: "phobos-a1",
          started: nowSec - 20,
        },
      ],
    };
    const quotaJson = {
      accounts: [
        {
          harness: "claude-code",
          account: "/home/u/.claude",
          name: "Claude Code",
          read: nowSec - 10,
          pools: [
            {
              name: null,
              windows: [
                { name: "5h", minutes: 300, left: 68, resets: nowSec + 7200 },
                { name: "7d", minutes: 10_080, left: 75, resets: nowSec + 200_000, pace: 5 },
              ],
            },
          ],
        },
        {
          harness: "codex",
          account: "codex-work",
          name: "Codex",
          read: nowSec - 10,
          banked_resets: 3,
          pools: [
            {
              name: null,
              windows: [{ name: "5h", minutes: 300, left: 44, resets: nowSec + 5000 }],
            },
          ],
        },
        {
          harness: "kiro",
          account: "kiro-acc",
          name: "Kiro",
          read: nowSec - 10,
          pools: [],
          credits: {
            left: 350,
            currency: null,
            parts: [
              { name: "Included", left: 250, expires: nowSec + 86_400 * 5 + 120 },
              { name: "Rollover", left: 100, expires: null },
            ],
          },
        },
        {
          harness: "opencode",
          account: "or-acc",
          name: "OpenRouter",
          read: nowSec - 10,
          pools: [],
          credits: { left: 31.2, currency: "USD", spent_month: 8.75, spent: 92.1 },
        },
      ],
    };

    const terminals = [
      {
        address: "t1",
        state: "live",
        cwd: "/work/app",
        status: "blocked",
        program: { key: "claude", name: "Claude Code", icon: "icons/claude.svg", agent: true },
        records: { "sub-1": { description: "Trace VFD colors" } },
        labels: {
          "ork.session": sessionUuid,
          "ork.name": "phobos-a1",
          "ork.harness": "claude-code",
          "ork.model": "claude-sonnet-4-6",
          "ork.effort": "high",
          "ork.state": "asking",
          "ork.agents": "1",
          "ork.focus": "Polishing https://github.com/org/app/pull/42",
        },
      },
      {
        address: "remote-box/t9",
        machine: "remote-box",
        state: "live",
        cwd: "/srv/app",
        status: "working",
        program: { key: "claude", name: "Claude Code", icon: "icons/claude.svg", agent: true },
        labels: {
          "ork.name": "europa-r9",
          "ork.harness": "claude-code",
          "ork.run": "7",
        },
      },
    ];
    const panes = [
      {
        pane: "p1",
        tab: "tab-1",
        terminal: "t1",
        cwd: "/work/app",
        branch: "feat/herdr-amp",
        status: "blocked",
        focused: true,
        zoomed: false,
        program: { key: "claude", name: "Claude Code", icon: "icons/claude.svg", agent: true },
      },
    ];
    const spaces = [
      {
        id: "sp-1",
        name: "app",
        folder: "/work/app",
        machine: null,
        active: true,
        tabs: [{ id: "tab-1", index: 1, name: "1", named: false, active: true, status: "blocked" }],
      },
      {
        id: "sp-2",
        name: "srv",
        folder: "/srv/app",
        machine: "remote-box",
        active: false,
        tabs: [],
      },
    ];

    resetHerdrStubs({
      isChecking: true,
      spaces,
      panes,
      terminals,
      focused: { space: "sp-1", tab: "tab-1", pane: "p1", terminal: "t1", shown: null },
      hc: async () => ({ code: 1, stdout: "", stderr: "busy" }),
      exec: async (_bin, args) => {
        if (args[0] === "status") {
          return { code: 0, stdout: JSON.stringify(statusJson), stderr: "" };
        }
        if (args[0] === "quota") {
          return { code: 0, stdout: JSON.stringify(quotaJson), stderr: "" };
        }
        if (args[0] === "mail" && args[1] === "send") {
          return { code: 0, stdout: `mailed to ${args[3]}\n`, stderr: "" };
        }
        return { code: 0, stdout: "", stderr: "" };
      },
    });

    const cx = createMockCx();

    // Floating desk (`bare: false`) shows visible "AGENTS" rack title and "Orkest" on status failure.
    const desk = new OrkAmp();
    desk.init({ bare: false }, cx);
    desk.statusFailed = true;
    const deskText = collectElementTexts(desk.render(cx)).join(" | ");
    assert.ok(deskText.includes("AGENTS"));
    assert.ok(deskText.includes("Orkest"));
    desk.close();

    // Docked panel (`bare: true`) shows "AGENTS" + sub-agent count + EQ tray.
    const panel = new OrkAmp();
    panel.init({ bare: true, allSpaces: true }, cx);
    panel.deckHeight = 640;
    panel.deckWidth = 420;
    setChecking(false);
    await panel.refreshAll(cx);

    assert.ok(getHerdrCalls().exec.some((c) => c.args.join(" ") === "quota --json --cached"));
    assert.ok(!getHerdrCalls().exec.some((c) => c.args.join(" ") === "quota --json"));

    const inboxText = collectElementTexts(panel.render(cx)).join(" | ");
    assert.match(inboxText, /AGENTS/u);
    assert.match(inboxText, /NEEDS YOU/u);
    assert.match(inboxText, /PHOBOS/u);
    assert.match(inboxText, /2 SUB/u);
    assert.match(inboxText, /USAGE/u);

    // Remote `ork.run` terminal stays isolated from local runs: FOLLOW focuses remote terminal, Steer/Message omitted.
    const inbox = panel.inbox();
    const remoteRow = inbox.rows.find((r) => r.terminal === "remote-box/t9");
    assert.ok(remoteRow);
    panel.selectAgent(remoteRow);
    const remoteInspectorText = collectElementTexts(panel.render(cx)).join(" | ");
    assert.match(remoteInspectorText, /FOLLOW/u);
    assert.doesNotMatch(remoteInspectorText, /Steer/u);
    assert.doesNotMatch(remoteInspectorText, /Message/u);
    panel.followRun(remoteRow);
    assert.deepEqual(getHerdrCalls().run.at(-1), {
      name: "agent.focus",
      args: { terminal: "remote-box/t9" },
    });
    assert.ok(!getHerdrCalls().run.some((c) => c.name === "terminal.open"));

    // Local busy session delivers via `ork mail send --to <id> <text>`.
    const localRow = inbox.visible.find((r) => r.shortName === "phobos");
    assert.ok(localRow);
    panel.selectAgent(localRow);
    panel.composing = true;
    panel.inboxInput.set_value("Check VFD contrast");
    panel.sendAgentMessage(cx);
    await Promise.all(cx.spawned);
    assert.ok(
      getHerdrCalls().exec.some(
        (c) =>
          c.args[0] === "mail" &&
          c.args[1] === "send" &&
          c.args[2] === "--to" &&
          c.args[3] === sessionUuid &&
          c.args[4] === "Check VFD contrast",
      ),
    );

    // Open Usage drawer immediately fetches live `ork quota --json` even after recent `--cached`.
    panel.toggleUsage(true, cx);
    await Promise.all(cx.spawned);
    assert.ok(getHerdrCalls().exec.some((c) => c.args.join(" ") === "quota --json"));

    let usageText = collectElementTexts(panel.render(cx)).join(" | ");
    assert.match(usageText, /QUOTA MONITOR/u);
    assert.match(usageText, /USD 92\.10/u);
    assert.match(usageText, /All time/u);
    assert.match(usageText, /USD 8\.75/u);
    assert.match(usageText, /Month to date/u);

    const codexPool = panel.quotaAccounts.find((a) => a.accountId === "codex-work");
    assert.equal(codexPool.bankedResets, 3);

    const kiroCredit = panel.quotaAccounts.find((a) => a.accountId === "kiro-acc" && a.isCredits);
    assert.ok(kiroCredit);
    panel.expandedCredit = kiroCredit.id;
    usageText = collectElementTexts(panel.render(cx)).join(" | ");
    assert.match(usageText, /Included: 250 cr left · expires in 5d/u);
    assert.match(usageText, /Rollover: 100 cr left/u);

    // Shared balance persistence: a balance saved in Winamp (`ork.balance.openai`) shows in plain `ork` and vice versa,
    // with `MANUAL · <date>` and without dead `apiSpending` / `walletSpendingSource` state.
    assert.equal("walletSpendingSource" in panel, false);
    assert.equal("apiSpending" in panel, false);
    panel.editingWallet = "ork.balance.openai";
    panel.balanceCurrency = "USD";
    panel.balanceInput.set_value("42.50");
    panel.balanceInput._listeners.get("submit")?.[0]?.({}, cx);
    usageText = collectElementTexts(panel.render(cx)).join(" | ");
    assert.match(usageText, /USD 42\.50/u);
    assert.match(usageText, /MANUAL · \d{4}-\d{2}-\d{2}(?: \| |$)/u);
    assert.doesNotMatch(usageText, /SPENDING NOT CONFIGURED/u);

    setChecking(true);
    const plain = new OrkPlain();
    plain.init({ mode: "usage" }, cx);
    assert.equal(plain.walletReading("openai")?.amount, "USD 42.50");
    plain.editingWallet = "ork.balance.gemini";
    plain.balanceCurrency = "CAD";
    plain.balanceInput.set_value("19.00");
    plain.saveBalance(cx);
    plain.close();
    setChecking(false);
    assert.equal(panel.walletReading("gemini")?.amount, "CAD 19.00");

    // Pressing "2" while Usage drawer is open switches back to agents mode and opens the new-agent form.
    panel.editingWallet = "ork.balance.openai";
    panel.drawerFocus.focus();
    panel.handleKeyDown({ key: "2" }, cx);
    assert.equal(panel.mode, "agents");
    assert.equal(panel.editingWallet, null);
    assert.equal(panel.showMission, true);
    panel.close();

    // Render `ork-amp` in `role: "usage-dock"` (collapsed and expanded + manual `--refresh` SYNC).
    setChecking(true);
    const dock = new OrkAmp();
    dock.init({ bare: true, role: "usage-dock" }, cx);
    setChecking(false);
    dock.deckWidth = 960;
    dock.deckHeight = 46;
    await dock.refreshAll(cx);
    assert.match(collectElementTexts(dock.render(cx)).join(" | "), /CLAUDE CODE/u);

    dock.toggleUsageDock(true, cx);
    dock.deckHeight = 326;
    await dock.refreshAll(cx, { forceQuota: true });
    await Promise.all(cx.spawned);
    assert.ok(getHerdrCalls().exec.some((c) => c.args.join(" ") === "quota --json --refresh"));
    const expandedDockText = collectElementTexts(dock.render(cx)).join(" | ");
    assert.match(expandedDockText, /QUOTA MONITOR/u);
    assert.match(expandedDockText, /SYNC/u);
    dock.close();
  });

  it("stamps REFRESHED from newest account read and uses --cached only while hidden", async () => {
    const nowSec = Math.floor(Date.now() / 1000);
    const newestReadSec = nowSec - 2700;
    const stampDate = new Date(newestReadSec * 1000);
    const hh = String(stampDate.getHours()).padStart(2, "0");
    const mm = String(stampDate.getMinutes()).padStart(2, "0");
    const expectedStamp = `${stampDate.getMonth() + 1}/${stampDate.getDate()} · ${hh}:${mm}`;

    const quotaJson = {
      accounts: [
        {
          harness: "claude-code",
          account: "/u/.claude",
          name: "Claude Code",
          read: nowSec - 7500,
          pools: [{ name: null, windows: [{ name: "5h", minutes: 300, left: 60 }] }],
        },
        {
          harness: "codex",
          account: "/u/.codex",
          name: "Codex",
          read: newestReadSec,
          pools: [{ name: null, windows: [{ name: "7d", minutes: 10_080, left: 70 }] }],
        },
      ],
    };
    const hiddenPanelLayout = {
      id: "root",
      children: [{ id: "panel", hidden: true, children: [{ id: "panel-body", active: "ork" }] }],
    };
    const filesPanelLayout = {
      id: "root",
      children: [{ id: "panel", hidden: false, children: [{ id: "panel-body", active: "files" }] }],
    };
    const shownPanelLayout = {
      id: "root",
      children: [{ id: "panel", hidden: false, children: [{ id: "panel-body", active: "ork" }] }],
    };

    resetHerdrStubs({
      isChecking: false,
      layout: hiddenPanelLayout,
      spaces: [],
      panes: [],
      terminals: [],
      exec: async (_bin, args) => {
        if (args[0] === "status") {
          return { code: 0, stdout: JSON.stringify({ sessions: [], runs: [] }), stderr: "" };
        }
        if (args[0] === "quota") {
          return { code: 0, stdout: JSON.stringify(quotaJson), stderr: "" };
        }
        return { code: 0, stdout: "", stderr: "" };
      },
    });

    const cx = createMockCx();
    const drain = async () => {
      while (cx.spawned.length > 0) await Promise.all(cx.spawned.splice(0));
    };
    const panel = new OrkAmp();
    panel.init({ bare: true, mode: "usage" }, cx);
    cx.spawned.shift();
    await drain();

    const quotaCalls = () =>
      getHerdrCalls()
        .exec.filter((c) => c.args[0] === "quota")
        .map((c) => c.args.join(" "));
    assert.ok(quotaCalls().length >= 1);
    assert.ok(quotaCalls().every((c) => c === "quota --json --cached"));

    setLayout(filesPanelLayout);
    panel.nextPollAt = 0;
    panel.cacheChecked = Date.now() - 60_000;
    cx.intervals[0].fn(cx);
    await drain();
    assert.ok(quotaCalls().every((c) => c === "quota --json --cached"));

    setLayout(shownPanelLayout);
    panel.render(cx);
    await drain();
    assert.ok(quotaCalls().includes("quota --json"));
    const rendered = collectElementTexts(panel.render(cx)).join(" | ");
    assert.ok(rendered.includes(`REFRESHED ${expectedStamp}`), rendered);
    panel.close();

    // Hidden `usage-dock` also stays `--cached`-only, then runs due check when shown (folded 44px bar).
    resetHerdrStubs({
      isChecking: false,
      layout: { id: "root", children: [{ id: "usage-dock", hidden: true, size: { px: 44 } }] },
      exec: async (_bin, args) => ({
        code: 0,
        stdout: JSON.stringify(args[0] === "quota" ? quotaJson : { sessions: [], runs: [] }),
        stderr: "",
      }),
    });
    const dockCx = createMockCx();
    const drainDock = async () => {
      while (dockCx.spawned.length > 0) await Promise.all(dockCx.spawned.splice(0));
    };
    const dock = new OrkAmp();
    dock.init({ bare: true, role: "usage-dock" }, dockCx);
    dockCx.spawned.shift();
    await drainDock();
    assert.ok(quotaCalls().every((c) => c === "quota --json --cached"));

    setLayout({ id: "root", children: [{ id: "usage-dock", hidden: false, size: { px: 44 } }] });
    dock.render(dockCx);
    await drainDock();
    assert.ok(quotaCalls().includes("quota --json"));
    dock.close();
  });
});

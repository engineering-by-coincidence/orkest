// Integration tests for Orkest branding, quota refresh modes (45s TTL vs forced `--refresh` vs `--cached`),
// remote `ork.run` terminal isolation ("Follow" focuses remote terminal, "Steer" omitted),
// manual API balances, Kiro `credits.parts[]` Details disclosure, and OpenRouter spending rows.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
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

describe("Orkest plugin review behaviors", () => {
  let tempRoot;
  let herdrHome;
  let fakeOrk;
  let OrkMod;
  let OrkTabs;

  before(async () => {
    tempRoot = mkdtempSync(path.join(tmpdir(), "ork-herdr-review-"));
    herdrHome = path.join(tempRoot, "herdr-home");
    fakeOrk = path.join(tempRoot, "bin", "ork");
    execFileSync("mkdir", ["-p", path.dirname(fakeOrk)]);
    writeFileSync(fakeOrk, "#!/bin/sh\nexit 0\n");
    chmodSync(fakeOrk, 0o755);

    execFileSync("sh", [INSTALL_SH, "--ork", fakeOrk], {
      env: { ...process.env, HERDR_APP_HOME: herdrHome },
    });

    OrkMod = (await import(pathToFileURL(path.join(herdrHome, "mods/ork/main.js")).href)).default;
    OrkTabs = (await import(pathToFileURL(path.join(herdrHome, "mods/ork-tabs/main.js")).href))
      .default;
  });

  after(() => {
    if (tempRoot) rmSync(tempRoot, { recursive: true, force: true });
  });

  it("keeps Orkest in user-facing titles, search words, and 82px tab button while keys stay ork", () => {
    const orkManifest = JSON.parse(
      readFileSync(path.join(herdrHome, "mods/ork/mod.json"), "utf8"),
    );
    const tabsManifest = JSON.parse(
      readFileSync(path.join(herdrHome, "mods/ork-tabs/mod.json"), "utf8"),
    );
    assert.equal(orkManifest.name, "Orkest");
    assert.ok(orkManifest.palette.every((cmd) => cmd.title.startsWith("Orkest:")));
    assert.ok(orkManifest.palette.every((cmd) => cmd.words?.includes("orkest")));
    assert.equal(tabsManifest.palette[0].command, "ork-tabs.toggle");
    assert.equal(tabsManifest.palette[0].title, "Orkest: Toggle Dock Panel");
    assert.ok(tabsManifest.palette[0].words.includes("orkest"));

    resetHerdrStubs({
      spaces: [{ id: "sp-1", name: "app", active: true, tabs: [{ id: "t1", index: 1, name: "1", active: true }] }],
      panes: [],
      terminals: [],
    });
    const cx = createMockCx();
    const tabs = new OrkTabs();
    tabs.init({}, cx);
    // 82px Orkest + 64px Files + 86px Changes = 232px; 110 + 232 + 51 chrome = 393px threshold.
    tabs.rowWidth = 392;
    assert.doesNotMatch(collectElementTexts(tabs.render(cx)).join(" | "), /Orkest/u);
    tabs.rowWidth = 393;
    assert.match(collectElementTexts(tabs.render(cx)).join(" | "), /Orkest/u);
    tabs.close();
  });

  it("uses --cached in background, ork quota --json on 45s Usage TTL, and --refresh on R or button", async () => {
    const nowSec = Math.floor(Date.now() / 1000);
    const quotaJson = {
      accounts: [
        {
          harness: "codex",
          account: "/home/u/.codex",
          name: "Codex",
          read: nowSec - 10,
          pools: [{ name: null, windows: [{ name: "5h", minutes: 300, left: 75, resets: nowSec + 3600 }] }],
        },
      ],
    };

    resetHerdrStubs({
      isChecking: true,
      spaces: [],
      panes: [],
      terminals: [],
      exec: async (_bin, args) => {
        if (args[0] === "status") return { code: 0, stdout: JSON.stringify({ sessions: [], runs: [] }), stderr: "" };
        if (args[0] === "quota") return { code: 0, stdout: JSON.stringify(quotaJson), stderr: "" };
        return { code: 0, stdout: "", stderr: "" };
      },
    });

    const cx = createMockCx();
    const ork = new OrkMod();
    ork.init({ bare: true }, cx);
    setChecking(false);

    // 1. Agents mode passive poll + pressing R in agents mode both stay `--cached`.
    await ork.refreshAll(cx);
    ork.focusHandle.focus();
    ork.handleKeyDown({ key: "r" }, cx);
    await Promise.all(cx.spawned);
    const quotaCalls = () =>
      getHerdrCalls()
        .exec.filter((c) => c.args[0] === "quota")
        .map((c) => c.args.join(" "));
    assert.ok(quotaCalls().every((c) => c === "quota --json --cached"));

    // 2. Opening Usage requests `ork quota --json` (store-fresh check, without --cached or --refresh).
    ork.toggleUsage(true, cx);
    await Promise.all(cx.spawned);
    assert.ok(quotaCalls().includes("quota --json"));
    assert.ok(!quotaCalls().includes("quota --json --refresh"));

    // 3. Before 45s elapses, polling Usage does not re-run `ork quota --json`.
    const countAfterOpen = quotaCalls().filter((c) => c === "quota --json").length;
    await ork.refreshAll(cx);
    await Promise.all(cx.spawned);
    assert.equal(quotaCalls().filter((c) => c === "quota --json").length, countAfterOpen);

    // 4. Once 45s has elapsed while Usage is open, polling requests `ork quota --json` again.
    ork.quotaPolledAtMs = Date.now() - 46_000;
    await ork.refreshAll(cx);
    await Promise.all(cx.spawned);
    assert.equal(quotaCalls().filter((c) => c === "quota --json").length, countAfterOpen + 1);

    // 5. Pressing R (or Refresh button) while Usage is open forces `ork quota --json --refresh`.
    ork.drawerFocus.focus();
    ork.handleKeyDown({ key: "r" }, cx);
    await Promise.all(cx.spawned);
    assert.ok(quotaCalls().includes("quota --json --refresh"));
    ork.close();
  });

  it("stamps Last successful refresh from the newest account read and uses only --cached while dock is closed", async () => {
    const nowSec = Math.floor(Date.now() / 1000);
    const olderReadSec = nowSec - 7500;
    const newestReadSec = nowSec - 2700;
    const expectedStamp = (() => {
      const d = new Date(newestReadSec * 1000);
      const hh = String(d.getHours()).padStart(2, "0");
      const mm = String(d.getMinutes()).padStart(2, "0");
      return `${d.getMonth() + 1}/${d.getDate()} · ${hh}:${mm}`;
    })();

    const quotaJson = {
      accounts: [
        {
          harness: "claude-code",
          account: "/home/u/.claude",
          name: "Claude Code",
          read: olderReadSec,
          pools: [{ name: null, windows: [{ name: "5h", minutes: 300, left: 60, resets: nowSec + 3600 }] }],
        },
        {
          harness: "codex",
          account: "/home/u/.codex",
          name: "Codex",
          read: newestReadSec,
          pools: [{ name: null, windows: [{ name: "7d", minutes: 10_080, left: 70, resets: nowSec + 86_400 }] }],
        },
      ],
    };

    const closedDockLayout = {
      id: "root",
      children: [{ id: "panel", hidden: true, children: [{ id: "panel-body", active: "ork" }] }],
    };
    const filesDockLayout = {
      id: "root",
      children: [{ id: "panel", hidden: false, children: [{ id: "panel-body", active: "files" }] }],
    };
    const openDockLayout = {
      id: "root",
      children: [{ id: "panel", hidden: false, children: [{ id: "panel-body", active: "ork" }] }],
    };

    resetHerdrStubs({
      isChecking: false,
      layout: closedDockLayout,
      spaces: [],
      panes: [],
      terminals: [],
      exec: async (_bin, args) => {
        if (args[0] === "status") return { code: 0, stdout: JSON.stringify({ sessions: [], runs: [] }), stderr: "" };
        if (args[0] === "quota") return { code: 0, stdout: JSON.stringify(quotaJson), stderr: "" };
        return { code: 0, stdout: "", stderr: "" };
      },
    });

    const cx = createMockCx();
    const drain = async () => {
      while (cx.spawned.length > 0) {
        const batch = cx.spawned.splice(0);
        await Promise.all(batch);
      }
    };
    const ork = new OrkMod();
    ork.init({ bare: true, mode: "usage" }, cx);
    // Drop the long-lived `nextCommand()` loop (`cx.spawned[0]`) before draining refresh tasks.
    cx.spawned.shift();
    await drain();

    const quotaCalls = () =>
      getHerdrCalls()
        .exec.filter((c) => c.args[0] === "quota")
        .map((c) => c.args.join(" "));

    // Even though mode is "usage" and the OS window is visible, the dock is hidden: only `--cached` runs.
    assert.ok(quotaCalls().length >= 1);
    assert.ok(quotaCalls().every((c) => c === "quota --json --cached"));

    // Fire the 5-second timer when cache TTL has expired and when dock shows Files: still only `--cached`.
    setLayout(filesDockLayout);
    ork.nextPollAt = 0;
    ork.cacheChecked = Date.now() - 60_000;
    ork.quotaPolledAtMs = 0;
    assert.equal(cx.intervals.length, 1);
    cx.intervals[0].fn(cx);
    await drain();
    assert.ok(quotaCalls().every((c) => c === "quota --json --cached"));

    // Opening the Orkest dock triggers `ork quota --json` and stamps `newestReadSec` (not Date.now()).
    setLayout(openDockLayout);
    ork.render(cx);
    await drain();
    assert.ok(quotaCalls().includes("quota --json"));
    assert.equal(ork.quotaUpdatedAt, expectedStamp);
    const usageText = collectElementTexts(ork.render(cx)).join(" | ");
    assert.ok(usageText.includes(`Last successful refresh · ${expectedStamp}`), usageText);
    ork.close();
  });

  it("keeps remote ork.run terminals separate from local runs: Follow focuses terminal and Steer is omitted", async () => {
    const nowSec = Math.floor(Date.now() / 1000);
    const statusJson = {
      sessions: [],
      runs: [
        {
          id: 4,
          kind: "run",
          harness: "codex",
          model: "gpt-6-sol",
          directory: "/work/local",
          started: nowSec - 20,
        },
      ],
    };
    const terminals = [
      {
        address: "devbox/t9",
        machine: "devbox",
        state: "live",
        cwd: "/home/dev/remote",
        program: { key: "agy", name: "Antigravity", agent: true },
        labels: {
          "ork.run": "4",
          "ork.harness": "antigravity",
          "ork.model": "gemini-3.8-flash-high",
          "ork.state": "working",
          "ork.focus": "Remote task",
        },
      },
    ];

    resetHerdrStubs({
      isChecking: true,
      spaces: [],
      panes: [],
      terminals,
      exec: async (_bin, args) => {
        if (args[0] === "status") return { code: 0, stdout: JSON.stringify(statusJson), stderr: "" };
        if (args[0] === "quota") return { code: 0, stdout: JSON.stringify({ accounts: [] }), stderr: "" };
        return { code: 0, stdout: "", stderr: "" };
      },
    });

    const cx = createMockCx();
    const ork = new OrkMod();
    ork.init({ allSpaces: true }, cx);
    setChecking(false);
    await ork.refreshAll(cx);

    const inbox = ork.inbox();
    const remoteRow = inbox.visible.find((r) => r.terminal === "devbox/t9");
    const localRow = inbox.visible.find((r) => !r.terminal && r.runId === 4);
    assert.ok(remoteRow);
    assert.ok(localRow);

    // Selecting remote run shows Follow + Preview, never Steer or Message.
    ork.selectAgent(remoteRow);
    const remoteInspectorText = collectElementTexts(ork.render(cx)).join(" | ");
    assert.match(remoteInspectorText, /Follow/u);
    assert.doesNotMatch(remoteInspectorText, /Steer/u);
    assert.doesNotMatch(remoteInspectorText, /Message/u);

    // Following remote run focuses `devbox/t9` and never launches local `ork run follow`.
    ork.followRun(remoteRow);
    assert.deepEqual(getHerdrCalls().run.at(-1), {
      name: "agent.focus",
      args: { terminal: "devbox/t9" },
    });
    assert.ok(!getHerdrCalls().run.some((c) => c.name === "terminal.open"));
    ork.close();
  });

  it("renders manual API balances, Kiro credits.parts Details disclosure, and OpenRouter spending rows", async () => {
    const nowSec = Math.floor(Date.now() / 1000);
    const quotaJson = {
      accounts: [
        {
          harness: "codex",
          account: "/home/u/.codex",
          name: "Codex",
          read: nowSec - 10,
          pools: [{ name: null, windows: [{ name: "7d", minutes: 10_080, left: 68, resets: nowSec + 86_400 }] }],
          credits: null,
          banked_resets: 2,
        },
        {
          harness: "kiro",
          account: "/home/u/.kiro",
          name: "Kiro",
          read: nowSec - 10,
          pools: [],
          credits: {
            left: 320,
            currency: null,
            unlimited: false,
            resets: null,
            parts: [
              { name: "Monthly plan", left: 250, expires: null },
              { name: "Bonus credits", left: 70, expires: nowSec + 86_400 * 14 + 120 },
            ],
          },
        },
        {
          harness: "opencode",
          account: "OPENROUTER_API_KEY",
          name: "OpenRouter",
          read: nowSec - 10,
          pools: [],
          credits: {
            left: 19.75,
            spent: 30.25,
            spent_month: 6.4,
            currency: "USD",
            unlimited: false,
            resets: null,
          },
        },
      ],
    };

    resetHerdrStubs({
      isChecking: true,
      spaces: [],
      panes: [],
      terminals: [],
      exec: async (_bin, args) => {
        if (args[0] === "status") return { code: 0, stdout: JSON.stringify({ sessions: [], runs: [] }), stderr: "" };
        if (args[0] === "quota") return { code: 0, stdout: JSON.stringify(quotaJson), stderr: "" };
        return { code: 0, stdout: "", stderr: "" };
      },
    });

    const cx = createMockCx();
    const ork = new OrkMod();
    ork.init({ mode: "usage" }, cx);
    setChecking(false);
    await ork.refreshAll(cx);
    await Promise.all(cx.spawned);

    const collapsedText = collectElementTexts(ork.render(cx)).join(" | ");
    assert.match(collapsedText, /Details ▾/u);
    assert.doesNotMatch(collapsedText, /Monthly plan: 250 cr left/u);
    assert.match(collapsedText, /OpenAI API ↗/u);
    assert.match(collapsedText, /Gemini API ↗/u);
    assert.match(collapsedText, /Prepaid \+ eligible credits/u);
    assert.match(collapsedText, /Set balance/u);
    assert.match(collapsedText, /USD 30\.25/u);
    assert.match(collapsedText, /All time/u);
    assert.match(collapsedText, /USD 6\.40/u);
    assert.match(collapsedText, /Month to date/u);

    // Expand Kiro's Details disclosure.
    const kiroAccount = ork.quotaAccounts.find((a) => a.harness === "kiro");
    ork.expandedCredit = kiroAccount.id;
    const expandedText = collectElementTexts(ork.render(cx)).join(" | ");
    assert.match(expandedText, /Hide ▴/u);
    assert.match(expandedText, /Monthly plan: 250 cr left/u);
    assert.match(expandedText, /Bonus credits: 70 cr left · expires in 14d/u);

    // Save a manual CAD balance for OpenAI API and verify drawer output.
    ork.editingWallet = "ork.balance.openai";
    ork.balanceCurrency = "CAD";
    ork.balanceInput.set_value("25.00");
    ork.saveBalance(cx);
    const saved = JSON.parse(globalThis.localStorage.getItem("ork.balance.openai"));
    assert.equal(saved.amount, "CAD 25.00");

    const afterSaveText = collectElementTexts(ork.render(cx)).join(" | ");
    assert.match(afterSaveText, /CAD 25\.00/u);
    assert.match(afterSaveText, /Edit/u);
    assert.match(afterSaveText, /Manual · \d{4}-\d{2}-\d{2}(?: \| |$)/u);
    ork.close();
  });
});

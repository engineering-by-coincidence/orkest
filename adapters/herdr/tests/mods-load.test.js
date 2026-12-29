// Module loading, `init` + `render`, messaging, worker follow/steer, resume, and launch tests
// against an installed copy of `ork`, `ork-pane`, and `ork-tabs` with Herdr/GPUI stand-ins.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, before, describe, it } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

import {
  collectElementTexts,
  createMockCx,
  getHerdrCalls,
  getSharedValue,
  resetHerdrStubs,
  setChecking,
} from "./helpers/herdr-stubs.js";

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const ADAPTER_DIR = path.resolve(TEST_DIR, "..");
const INSTALL_SH = path.join(ADAPTER_DIR, "install.sh");

function listJsFiles(dir) {
  const results = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) results.push(...listJsFiles(full));
    else if (entry.isFile() && entry.name.endsWith(".js")) results.push(full);
  }
  return results.sort();
}

describe("installed Herdr mods: load, init, render, and actions", () => {
  let tempRoot;
  let herdrHome;
  let fakeOrk;
  let OrkMod;
  let OrkPane;
  let OrkTabs;
  let resumeModule;

  before(async () => {
    tempRoot = mkdtempSync(path.join(tmpdir(), "ork-herdr-mods-"));
    herdrHome = path.join(tempRoot, "herdr-home");
    fakeOrk = path.join(tempRoot, "bin", "ork");
    execFileSync("mkdir", ["-p", path.dirname(fakeOrk)]);
    writeFileSync(fakeOrk, "#!/bin/sh\nexit 0\n");
    chmodSync(fakeOrk, 0o755);

    execFileSync("sh", [INSTALL_SH, "--ork", fakeOrk], {
      env: { ...process.env, HERDR_APP_HOME: herdrHome },
    });

    const jsFiles = listJsFiles(path.join(herdrHome, "mods"));
    assert.ok(jsFiles.length >= 15, "expected installed mod and shared JS files");
    for (const file of jsFiles) {
      await import(pathToFileURL(file).href);
    }

    OrkMod = (await import(pathToFileURL(path.join(herdrHome, "mods/ork/main.js")).href)).default;
    OrkPane = (await import(pathToFileURL(path.join(herdrHome, "mods/ork-pane/main.js")).href))
      .default;
    OrkTabs = (await import(pathToFileURL(path.join(herdrHome, "mods/ork-tabs/main.js")).href))
      .default;
    resumeModule = await import(
      pathToFileURL(path.join(herdrHome, "mods/ork-pane/shared/resume.js")).href
    );
  });

  after(() => {
    if (tempRoot) rmSync(tempRoot, { recursive: true, force: true });
  });

  it("initializes and renders ork, ork-pane, and ork-tabs with populated sessions, runs, and readings", async () => {
    const nowSec = Math.floor(Date.now() / 1000);
    const sessionUuid = "12345678-1234-4321-8765-123456789abc";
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
          branch: "feat/herdr-plugin",
          state: "working",
          since: nowSec - 45,
          started: nowSec - 600,
          asking: { main: nowSec - 10 },
          agents: [{ id: "sub-1", kind: "Explore", since: nowSec - 20 }],
          focus: "Implementing https://github.com/org/app/pull/19",
        },
      ],
      runs: [
        {
          id: 4,
          kind: "run",
          harness: "codex",
          model: "gpt-6-astra",
          effort: "high",
          directory: "/work/app",
          caller: "phobos-a1",
          started: nowSec - 30,
          seconds: null,
          failure: null,
        },
      ],
    };
    const quotaJson = {
      accounts: [
        {
          harness: "claude-code",
          account: "/home/u/.claude",
          name: "Claude Code",
          read: nowSec - 15,
          pools: [
            {
              name: null,
              windows: [
                { name: "5h", minutes: 300, left: 62, resets: nowSec + 7200 },
                { name: "7d", minutes: 10_080, left: 74, resets: nowSec + 200_000, pace: 8 },
              ],
            },
          ],
          credits: null,
        },
        {
          harness: "opencode",
          account: "OPENROUTER_API_KEY",
          name: "OpenRouter",
          read: nowSec - 15,
          pools: [],
          credits: { left: 24.5, currency: "USD", unlimited: false, resets: null },
        },
        {
          harness: "kiro",
          account: "/home/u/.kiro",
          name: "Kiro",
          read: nowSec - 15,
          pools: [],
          credits: { left: 320, currency: null, unlimited: false, resets: null },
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
        records: { "sub-1": { description: "Check layout tree" } },
        labels: {
          "ork.session": sessionUuid,
          "ork.name": "phobos-a1",
          "ork.harness": "claude-code",
          "ork.model": "claude-sonnet-4-6",
          "ork.effort": "high",
          "ork.state": "asking",
          "ork.agents": "1",
          "ork.focus": "Implementing https://github.com/org/app/pull/19",
        },
      },
      {
        address: "t2",
        state: "live",
        cwd: "/work/app",
        program: { key: "zsh", name: "zsh", shell: true, agent: false },
        labels: {
          "ork.session": "87654321-4321-1234-8765-abcdef123456",
          "ork.name": "deimos-b2",
          "ork.harness": "codex",
          "ork.focus": "Earlier session",
        },
      },
      {
        address: "t3",
        state: "live",
        cwd: "/work/app",
        status: "working",
        program: { key: "kiro-cli", name: "Kiro", agent: true },
        labels: { "ork.run": "5", "ork.harness": "kiro", "ork.model": "claude-haiku-5.5" },
      },
    ];
    const panes = [
      {
        pane: "p1",
        tab: "tab-1",
        terminal: "t1",
        cwd: "/work/app",
        branch: "feat/herdr-plugin",
        status: "blocked",
        focused: true,
        zoomed: false,
        program: { key: "claude", name: "Claude Code", icon: "icons/claude.svg", agent: true },
      },
      {
        pane: "p2",
        tab: "tab-1",
        terminal: "t2",
        cwd: "/work/app",
        branch: "feat/herdr-plugin",
        status: null,
        focused: false,
        zoomed: false,
        program: { key: "zsh", name: "zsh", shell: true, agent: false },
      },
      {
        pane: "p3",
        tab: "tab-1",
        terminal: "t3",
        cwd: "/work/app",
        branch: "feat/herdr-plugin",
        status: "working",
        focused: true,
        zoomed: false,
        program: { key: "kiro-cli", name: "Kiro", agent: true },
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
    ];

    resetHerdrStubs({
      isChecking: true,
      spaces,
      panes,
      terminals,
      focused: { space: "sp-1", tab: "tab-1", pane: "p1", terminal: "t1", shown: null },
      exec: async (_bin, args) => {
        if (args[0] === "status") return { code: 0, stdout: JSON.stringify(statusJson), stderr: "" };
        if (args[0] === "quota") return { code: 0, stdout: JSON.stringify(quotaJson), stderr: "" };
        return { code: 0, stdout: "", stderr: "" };
      },
    });

    const cx = createMockCx();
    const ork = new OrkMod();
    ork.init({ bare: true, mode: "agents" }, cx);
    setChecking(false);
    await ork.refreshAll(cx);

    // Passive poll must use `ork quota --json --cached`, never uncached `ork quota --json`.
    const execCalls = getHerdrCalls().exec;
    assert.ok(execCalls.some((c) => c.cmd === fakeOrk && c.args.join(" ") === "quota --json --cached"));
    assert.ok(!execCalls.some((c) => c.args.join(" ") === "quota --json"));
    assert.ok(getSharedValue("ork.telemetry"));

    const agentsTree = ork.render(cx);
    const agentsText = collectElementTexts(agentsTree).join(" | ");
    assert.match(agentsText, /Needs you/u);
    assert.match(agentsText, /phobos/u);

    // Render usage drawer and new-agent form as well.
    ork.mode = "usage";
    const usageText = collectElementTexts(ork.render(cx)).join(" | ");
    assert.match(usageText, /Quota remaining/u);
    assert.match(usageText, /API balances/u);
    assert.match(usageText, /USD 24\.50/u);
    assert.match(usageText, /API spending/u);

    ork.mode = "agents";
    ork.openNewAgentForm(spaces[0]);
    const formText = collectElementTexts(ork.render(cx)).join(" | ");
    assert.match(formText, /New agent/u);
    assert.doesNotMatch(formText, /Chief/u);
    ork.close();

    // Render `ork-pane` on both the active agent pane and the exited shell pane with Resume.
    resetHerdrStubs({
      props: { pane: "p1" },
      spaces,
      panes,
      terminals,
      shared: { "ork.telemetry": getSharedValue("ork.telemetry") },
    });
    const paneView = new OrkPane();
    paneView.init();
    const agentPaneText = collectElementTexts(paneView.render()).join(" | ");
    assert.match(agentPaneText, /phobos/u);
    assert.match(agentPaneText, /PR #19 ↗/u);

    // Local credit-only terminal without ork.quota still shows credits on the plain-look pane badge.
    resetHerdrStubs({
      props: { pane: "p3" },
      spaces,
      panes,
      terminals,
      shared: { "ork.telemetry": getSharedValue("ork.telemetry") },
    });
    assert.match(collectElementTexts(paneView.render()).join(" | "), /320 cr/u);

    resetHerdrStubs({ props: { pane: "p2" }, spaces, panes, terminals });
    const shellPaneText = collectElementTexts(paneView.render()).join(" | ");
    assert.match(shellPaneText, /Resume deimos/u);
    const target = resumeModule.resumeTarget(panes[1], terminals);
    assert.ok(target);
    assert.ok(target.args.includes("ork.session=87654321-4321-1234-8765-abcdef123456"));
    assert.deepEqual(target.args.slice(-4), [
      "codex",
      "--no-daemon",
      "resume",
      "87654321-4321-1234-8765-abcdef123456",
    ]);
    assert.ok(!target.args.includes("ork"));
    paneView.close();

    // Render `ork-tabs` in normal tab-bar mode and hidden-tabs popup mode.
    resetHerdrStubs({ spaces, panes, terminals });
    const tabsCx = createMockCx();
    const tabsView = new OrkTabs();
    tabsView.init({}, tabsCx);
    const tabsText = collectElementTexts(tabsView.render(tabsCx)).join(" | ");
    assert.match(tabsText, /Orkest/u);
    tabsView.close();

    resetHerdrStubs({ props: { hidden: ["tab-1"], overlay: "ov-1" }, spaces, panes, terminals });
    const menuTabs = new OrkTabs();
    menuTabs.init({}, tabsCx);
    assert.ok(menuTabs.render(tabsCx));
    menuTabs.close();
  });

  it("renders all three mods cleanly with empty data and with missing/failed data", async () => {
    for (const scenario of ["empty", "failed"]) {
      resetHerdrStubs({
        props: { pane: "missing-pane" },
        spaces: [],
        panes: [],
        terminals: [],
        exec: async () =>
          scenario === "empty"
            ? { code: 0, stdout: JSON.stringify({ sessions: [], runs: [], accounts: [] }), stderr: "" }
            : { code: 1, stdout: "", stderr: "failed" },
      });
      const cx = createMockCx();
      const ork = new OrkMod();
      ork.init({}, cx);
      await ork.refreshAll(cx, { forceQuota: scenario === "failed" });
      await Promise.all(cx.spawned);
      assert.ok(ork.render(cx));
      ork.mode = "usage";
      assert.ok(ork.render(cx));
      ork.close();

      const pane = new OrkPane();
      pane.init();
      assert.ok(pane.render());
      pane.close();

      const tabs = new OrkTabs();
      tabs.init({}, cx);
      assert.ok(tabs.render(cx));
      tabs.close();
    }
  });

  it("sends mail with plain-words receipt, steers/follows runs, and launches new agents directly", async () => {
    const nowSec = Math.floor(Date.now() / 1000);
    const statusJson = {
      sessions: [
        {
          name: "ares-01",
          harness: "claude-code",
          id: "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
          directory: "/work/app",
          state: "working",
          since: nowSec - 10,
        },
      ],
      runs: [
        {
          id: 9,
          kind: "run",
          harness: "codex",
          model: "gpt-6-sol",
          directory: "/work/app",
          started: nowSec - 15,
        },
      ],
    };

    resetHerdrStubs({
      spaces: [{ id: "sp-1", name: "app", folder: "/work/app", machine: null, active: true, tabs: [] }],
      hc: async () => ({ code: 1, stdout: "", stderr: "busy" }),
      exec: async (_bin, args) => {
        if (args[0] === "status") return { code: 0, stdout: JSON.stringify(statusJson), stderr: "" };
        if (args[0] === "quota") return { code: 0, stdout: JSON.stringify({ accounts: [] }), stderr: "" };
        if (args[0] === "mail" && args[1] === "send") {
          return {
            code: 0,
            stdout: "ares-01 is working, and reads this on the way or when its turn ends\n",
            stderr: "",
          };
        }
        if (args[0] === "run" && args[1] === "steer") {
          return {
            code: 0,
            stdout: "",
            stderr: "run 9 was interrupted, and goes on with that\n",
          };
        }
        return { code: 0, stdout: "", stderr: "" };
      },
    });

    const cx = createMockCx();
    const ork = new OrkMod();
    ork.init({ allSpaces: true }, cx);
    await ork.refreshAll(cx);

    const inbox = ork.inbox();
    const sessionRow = inbox.visible.find((r) => r.shortName === "ares");
    const runRow = inbox.visible.find((r) => r.runId === 9);
    assert.ok(sessionRow);
    assert.ok(runRow);

    // Send mail to busy session and verify plain-words receipt is shown in banner.
    ork.selectAgent(sessionRow);
    ork.inboxInput.set_value("Please check tests");
    ork.sendAgentMessage(cx);
    await Promise.all(cx.spawned);
    assert.equal(
      ork.bannerText,
      "ares-01 is working, and reads this on the way or when its turn ends",
    );
    assert.ok(
      getHerdrCalls().exec.some(
        (c) =>
          c.args[0] === "mail" &&
          c.args[1] === "send" &&
          c.args[2] === "--to" &&
          c.args[3] === "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" &&
          c.args[4] === "Please check tests",
      ),
    );

    // Follow and steer worker run 9.
    ork.followRun(runRow);
    assert.deepEqual(getHerdrCalls().run.at(-1), {
      name: "terminal.open",
      args: {
        argv: [fakeOrk, "run", "follow", "9"],
        folder: "/work/app",
        place: "tab",
      },
    });

    ork.selectAgent(runRow);
    ork.inboxInput.set_value("Focus on edge cases");
    ork.sendAgentMessage(cx);
    await Promise.all(cx.spawned);
    assert.equal(ork.bannerText, "run 9 was interrupted, and goes on with that");

    // Launch a new Codex agent directly via Herdr `tab.new`.
    ork.openNewAgentForm({ id: "sp-1", name: "app", folder: "/work/app" });
    ork.launchHarness = "codex";
    ork.launchModelInput.set_value("gpt-6-astra");
    ork.launchEffort = "high";
    ork.missionInput.set_value("Write unit tests");
    ork.spawnNewAgent(cx);
    assert.deepEqual(getHerdrCalls().run.at(-1), {
      name: "tab.new",
      args: {
        space: "sp-1",
        folder: "/work/app",
        argv: [
          "codex",
          "--no-daemon",
          "--model",
          "gpt-6-astra",
          "-c",
          'model_reasoning_effort="high"',
          "Write unit tests",
        ],
      },
    });
    ork.close();
  });
});

// Integration tests for `ork-amp-pane` (WindowShade, compact, expanded, all visualizers),
// `ork-amp-tabs`, `ork-amp-side` (all parts + menus), `ork-amp-deck`, `ork-amp-toast`, and empty/failed states.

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
  resetHerdrStubs,
  setChecking,
} from "./helpers/herdr-stubs.js";

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const ADAPTER_DIR = path.resolve(TEST_DIR, "..");
const INSTALL_SH = path.join(ADAPTER_DIR, "install.sh");

function listJsFiles(dir) {
  const out = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) out.push(...listJsFiles(full));
    else if (entry.isFile() && entry.name.endsWith(".js")) out.push(full);
  }
  return out.sort();
}

describe("installed Winamp chrome mods: pane, tabs, side, deck, toast, and empty/failed states", () => {
  let tempRoot;
  let herdrHome;
  let OrkAmp;
  let OrkAmpPane;
  let OrkAmpTabs;
  let OrkAmpSide;
  let OrkAmpDeck;
  let OrkAmpToast;

  before(async () => {
    tempRoot = mkdtempSync(path.join(tmpdir(), "ork-herdr-amp-chrome-"));
    herdrHome = path.join(tempRoot, "herdr-home");
    const fakeOrk = path.join(tempRoot, "bin", "ork");
    execFileSync("mkdir", ["-p", path.dirname(fakeOrk)]);
    writeFileSync(fakeOrk, "#!/bin/sh\nexit 0\n");
    chmodSync(fakeOrk, 0o755);

    execFileSync("sh", [INSTALL_SH, "--ork", fakeOrk], {
      env: { ...process.env, HERDR_APP_HOME: herdrHome },
    });

    for (const file of listJsFiles(path.join(herdrHome, "mods"))) {
      await import(pathToFileURL(file).href);
    }

    const loadMod = (rel) => import(pathToFileURL(path.join(herdrHome, rel)).href);
    OrkAmp = (await loadMod("mods/ork-amp/main.js")).default;
    OrkAmpPane = (await loadMod("mods/ork-amp-pane/main.js")).default;
    OrkAmpTabs = (await loadMod("mods/ork-amp-tabs/main.js")).default;
    const sideModule = await loadMod("mods/ork-amp-side/main.js");
    OrkAmpSide = sideModule.default;
    OrkAmpDeck = (await loadMod("mods/ork-amp-deck/main.js")).default;
    OrkAmpToast = (await loadMod("mods/ork-amp-toast/main.js")).default;
  });

  after(() => {
    if (tempRoot) rmSync(tempRoot, { recursive: true, force: true });
  });

  it("renders ork-amp-pane (all visualizers & deck heights), ork-amp-tabs, ork-amp-side, ork-amp-deck, and ork-amp-toast", async () => {
    const telemetry = {
      byTerminal: {
        t1: {
          label: "2h 72% · 5d 68% left",
          warning: false,
          stale: false,
          windows: [
            { unit: "2h", period: "5h", pct: 72 },
            { unit: "5d", period: "7d", pct: 68 },
          ],
          hint: "Claude · 68% left",
        },
      },
      fuelStrip: [],
    };
    const terminals = [
      {
        address: "t1",
        state: "live",
        cwd: "/work/app",
        status: "working",
        program: { key: "claude", name: "Claude Code", icon: "icons/claude.svg", agent: true },
        labels: {
          "ork.session": "11111111-2222-4333-8444-555555555555",
          "ork.name": "phobos-a1",
          "ork.harness": "claude-code",
          "ork.model": "claude-sonnet-4-6",
          "ork.effort": "high",
          "ork.focus": "Ship https://github.com/org/app/pull/42",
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
        status: "working",
        focused: true,
        zoomed: true,
        program: { key: "claude", name: "Claude Code", icon: "icons/claude.svg", agent: true },
      },
      {
        pane: "p2",
        tab: "tab-1",
        terminal: "t2",
        cwd: "/work/app",
        branch: "feat/herdr-amp",
        status: null,
        focused: false,
        zoomed: false,
        program: { key: "zsh", name: "zsh", shell: true, agent: false },
      },
    ];
    const spaces = [
      {
        id: "sp-1",
        name: "app",
        folder: "/work/app",
        machine: null,
        active: true,
        tabs: [{ id: "tab-1", index: 1, name: "1", named: false, active: true, status: "working" }],
      },
    ];
    const agents = [
      {
        address: "t1",
        name: "phobos-a1",
        status: "working",
        space: "sp-1",
        space_name: "app",
        tab: "tab-1",
        pane: "p1",
        focused: true,
        pinned: true,
        program: { key: "claude", name: "Claude Code", icon: "icons/claude.svg", agent: true },
      },
    ];

    const cx = createMockCx();

    // 1. `ork-amp-pane`: full (54px), WindowShade (30px), expanded (104px), all visualizers + ghost face tick + shell Resume.
    for (const visMode of ["spectrum", "wave", "vu", "spark", "off", "face"]) {
      for (const [barHeight, expanded] of [
        [54, false],
        [30, false],
        [104, true],
      ]) {
        resetHerdrStubs({
          props: { pane: "p1" },
          spaces,
          panes,
          terminals,
          agents,
          shared: {
            "ork.telemetry": telemetry,
            "ork-amp.visModes": { p1: visMode },
            "ork-amp.expandedPanes": { p1: expanded },
          },
        });
        const pv = new OrkAmpPane();
        pv.init({}, cx);
        pv.barWidth = 760;
        pv.barHeight = barHeight;
        pv.tick = 44;
        const text = collectElementTexts(pv.render(cx)).join(" | ");
        assert.match(text, /PHOBOS/u);
        pv.close();
      }
    }

    resetHerdrStubs({ props: { pane: "p2" }, spaces, panes, terminals });
    const shellPane = new OrkAmpPane();
    shellPane.init({}, cx);
    assert.match(collectElementTexts(shellPane.render(cx)).join(" | "), /Resume deimos/u);
    shellPane.close();

    // Credits show on the VFD pane badge when the account has named pools and none counts for the model.
    const nowMs = Date.now();
    resetHerdrStubs({
      isChecking: true,
      props: { pane: "p-codex" },
      spaces,
      panes: [
        {
          pane: "p-codex",
          tab: "tab-1",
          terminal: "t-codex",
          cwd: "/work/app",
          status: "working",
          focused: true,
          program: { key: "codex", name: "Codex", icon: "icons/codex.svg", agent: true },
        },
      ],
      terminals: [
        {
          address: "t-codex",
          state: "live",
          cwd: "/work/app",
          status: "working",
          program: { key: "codex", name: "Codex", icon: "icons/codex.svg", agent: true },
          labels: {
            "ork.session": "s-codex",
            "ork.name": "titan-c3",
            "ork.harness": "codex",
            "ork.model": "gpt-6-sol",
          },
        },
      ],
      shared: {
        "ork.telemetry": {
          fuelStrip: [
            {
              accountId: "/u/.codex",
              provider: "Codex",
              label: "Codex · GPT-5.3-Codex-Spark",
              poolName: "GPT-5.3-Codex-Spark",
              windowLabel: "5h",
              countdown: "1h",
              pct: 95,
              resetAt: nowMs + 3_600_000,
              fetchedAt: nowMs - 10_000,
              isRemaining: true,
              isCredits: false,
            },
            {
              accountId: "/u/.codex",
              provider: "Codex",
              label: "Codex",
              isCredits: true,
              creditsText: "85cr",
              fullCredits: "85 cr",
              fetchedAt: nowMs - 10_000,
            },
          ],
        },
      },
    });
    const creditBadgePane = new OrkAmpPane();
    creditBadgePane.init({}, cx);
    creditBadgePane.barWidth = 760;
    assert.match(collectElementTexts(creditBadgePane.render(cx)).join(" | "), /85CR/u);
    creditBadgePane.close();

    // Local credit-only terminal without ork.quota also shows cached credits via OrkAmp byTerminal.
    resetHerdrStubs({
      isChecking: true,
      props: { pane: "p-codex" },
      spaces,
      panes: [
        {
          pane: "p-codex",
          tab: "tab-1",
          terminal: "t-codex",
          cwd: "/work/app",
          status: "working",
          focused: true,
          program: { key: "kiro-cli", name: "Kiro", agent: true },
        },
      ],
      terminals: [
        {
          address: "t-codex",
          state: "live",
          cwd: "/work/app",
          status: "working",
          program: { key: "kiro-cli", name: "Kiro", agent: true },
          labels: { "ork.run": "5", "ork.harness": "kiro", "ork.model": "claude-haiku-5.5" },
        },
      ],
      exec: async (_bin, args) => ({
        code: 0,
        stdout: JSON.stringify(
          args[0] === "quota"
            ? {
                accounts: [
                  {
                    harness: "kiro",
                    account: "/u/.kiro",
                    name: "Kiro",
                    read: Math.floor(nowMs / 1000) - 10,
                    pools: [],
                    credits: { left: 320, currency: null, unlimited: false, resets: null },
                  },
                ],
              }
            : { sessions: [], runs: [] },
        ),
        stderr: "",
      }),
    });
    const kiroAmp = new OrkAmp();
    kiroAmp.init({ bare: true }, cx);
    setChecking(false);
    await kiroAmp.refreshAll(cx);
    kiroAmp.close();
    const kiroBadgePane = new OrkAmpPane();
    kiroBadgePane.init({}, cx);
    kiroBadgePane.barWidth = 760;
    assert.match(collectElementTexts(kiroBadgePane.render(cx)).join(" | "), /320 CR/u);
    kiroBadgePane.close();

    // 2. `ork-amp-tabs`: normal tab bar (keeping visible "ORKEST" button) + hidden overflow popup.
    resetHerdrStubs({
      spaces,
      panes,
      terminals,
      agents,
      settings: { layout: "ork-amp", theme: "ork-amp-subtle" },
      shared: { "ork.telemetry": telemetry },
    });
    const tabs = new OrkAmpTabs();
    tabs.init({}, cx);
    assert.ok(collectElementTexts(tabs.render(cx)).join(" | ").includes("ORKEST"));
    tabs.close();

    resetHerdrStubs({ props: { hidden: ["tab-1"], overlay: "ov-tabs" }, spaces, panes, terminals });
    const overflowTabs = new OrkAmpTabs();
    overflowTabs.init({}, cx);
    assert.ok(overflowTabs.render(cx));
    overflowTabs.close();

    // 3. `ork-amp-side`: parts `top`, `spaces`, `agents`, `foot` (full + narrow rail) and `SidebarMenu`.
    for (const part of ["top", "spaces", "agents", "foot"]) {
      for (const width of [268, 64]) {
        resetHerdrStubs({
          props: { part },
          spaces,
          panes,
          terminals,
          agents,
          updates: {
            app: { ready: true, available: true, downloading: false, version: "0.9.0" },
            mode: "manual",
          },
          layout: {
            id: "root",
            traffic_lights: [12, 16],
            children: [{ id: "sidebar", hidden: false, size: { px: width } }],
          },
        });
        const side = new OrkAmpSide();
        side.init({}, cx);
        side.width = width;
        assert.ok(side.render(cx));
        side.close?.();
      }
    }

    for (const menuProps of [
      { menu: "space", space: "sp-1", overlay: "ov-sp" },
      { menu: "machines", overlay: "ov-m" },
    ]) {
      resetHerdrStubs({
        props: menuProps,
        spaces,
        panes,
        hc: async () => ({
          code: 0,
          stdout: JSON.stringify({ machines: [{ name: "box", state: "connected", target: "box" }] }),
          stderr: "",
        }),
      });
      const menu = new OrkAmpSide();
      menu.init({}, cx);
      await Promise.all(cx.spawned);
      assert.ok(menu.render(cx));
      menu.close?.();
    }

    // 4. `ork-amp-deck`: full width + narrow rail, with telemetry and without telemetry.
    for (const [width, sharedState] of [
      [268, { "ork.telemetry": telemetry }],
      [64, {}],
    ]) {
      resetHerdrStubs({
        spaces,
        panes,
        terminals,
        agents,
        shared: sharedState,
        layout: {
          id: "root",
          children: [{ id: "sidebar", hidden: false, size: { px: width } }],
        },
      });
      const deck = new OrkAmpDeck();
      deck.init?.({}, cx);
      const deckText = collectElementTexts(deck.render(cx)).join(" | ");
      if (width >= 160) assert.ok(deckText.includes("HERDR AMP"));
    }

    // 5. `ork-amp-toast`: Winamp layout active vs plain layout fallback + `hc machine login` copy.
    for (const isAmp of [true, false]) {
      resetHerdrStubs({
        props: {
          title: "Session blocked",
          body: "box needs login; run hc machine login box",
          level: "error",
          overlay: "ov-toast",
        },
        layout: isAmp
          ? { id: "root", theme: "ork-amp-amber", children: [] }
          : { id: "root", theme: "default", children: [] },
      });
      const toast = new OrkAmpToast();
      toast.init?.({}, cx);
      const toastText = collectElementTexts(toast.render(cx)).join(" | ");
      assert.match(toastText, /hc machine login box/u);
      assert.match(toastText, /COPY|Copy/u);
    }
  });

  it("renders all six Winamp mods cleanly with empty data and with missing/failed data", async () => {
    for (const scenario of ["empty", "failed"]) {
      resetHerdrStubs({
        props: { pane: "missing", part: "agents", title: "", body: "" },
        spaces: [],
        panes: [],
        terminals: [],
        agents: [],
        exec: async () =>
          scenario === "empty"
            ? { code: 0, stdout: JSON.stringify({ sessions: [], runs: [], accounts: [] }), stderr: "" }
            : { code: 1, stdout: "", stderr: "failed" },
      });
      const cx = createMockCx();

      const amp = new OrkAmp();
      amp.init({}, cx);
      await amp.refreshAll(cx, { forceQuota: scenario === "failed" });
      await Promise.all(cx.spawned);
      assert.ok(amp.render(cx));
      amp.mode = "usage";
      assert.ok(amp.render(cx));
      amp.close();

      const dock = new OrkAmp();
      dock.init({ bare: true, role: "usage-dock" }, cx);
      await dock.refreshAll(cx, { forceQuota: scenario === "failed" });
      await Promise.all(cx.spawned);
      assert.ok(dock.render(cx));
      dock.close();

      const pane = new OrkAmpPane();
      pane.init({}, cx);
      assert.ok(pane.render(cx));
      pane.close();

      const tabs = new OrkAmpTabs();
      tabs.init({}, cx);
      assert.ok(tabs.render(cx));
      tabs.close();

      const side = new OrkAmpSide();
      side.init({}, cx);
      assert.ok(side.render(cx));
      side.close?.();

      const deck = new OrkAmpDeck();
      deck.init?.({}, cx);
      assert.ok(deck.render(cx));

      const toast = new OrkAmpToast();
      toast.init?.({}, cx);
      assert.ok(toast.render(cx));
    }
  });
});

// Regression tests for GPUI tree and action parity fixes across Plain and Winamp Herdr mods.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";

import { AMP_AGENTS_SORT_KEY } from "../shared/amp-palette.js";
import { deliverAgentMessage } from "../shared/controller.js";
import { agentDirectory } from "../shared/model.js";
import {
  collectElementTexts,
  createMockCx,
  getHerdrCalls,
  getSharedValue,
  resetHerdrStubs,
  setChecking,
} from "./helpers/herdr-stubs.js";
import { withInstalledMods } from "./helpers/installed-mods.js";

import { collectAttrValues, findElementById } from "./helpers/element-tree.js";

describe("GPUI parity regression fixes", () => {
  let herdrHome;
  let OrkMod;
  let OrkTabs;
  let OrkAmpMod;
  let OrkAmpPane;
  let OrkAmpTabs;
  let OrkAmpSide;

  withInstalledMods(async ({ loadMod, herdrHome: home }) => {
    herdrHome = home;
    OrkMod = await loadMod("ork");
    OrkTabs = await loadMod("ork-tabs");
    OrkAmpMod = await loadMod("ork-amp");
    OrkAmpPane = await loadMod("ork-amp-pane");
    OrkAmpTabs = await loadMod("ork-amp-tabs");
    OrkAmpSide = await loadMod("ork-amp-side");
  });

  it("counts down the five-hour reset in the folded bar and open monitor without repeating it", (t) => {
    let now = 1_800_000_000_000;
    t.mock.method(Date, "now", () => now);
    resetHerdrStubs();
    const cx = createMockCx();
    const dock = new OrkAmpMod();
    dock.init({ bare: true, role: "usage-dock" }, cx);
    const pool = { provider: "Claude", weekly: 80, weekResetAt: now + 172_800_000,
      fiveHour: 26, fiveResetAt: now + 4_920_000, fiveReset: "old" };
    dock.quotaAccounts = [pool, { provider: "Codex", weekly: 61 }, { provider: "Agy", fiveHour: 100 }];
    const texts = () => collectElementTexts(dock.render(cx));
    const count = (time) => texts().filter((s) => s === time).length;
    dock.deckWidth = 960;
    dock.deckHeight = 44;
    assert.equal(count("1H 22M"), 1);
    assert.equal(count("2D"), 1);
    now += 60_000;
    dock.deckHeight = 326;
    assert.ok(findElementById(dock.render(cx), "usage-dock-panel").attrs.h > 0);
    assert.equal(count("1H 21M"), 2);
    dock.deckWidth = 300;
    assert.equal(count("1H 21M"), 2);
    pool.weekly = pool.weekResetAt = null;
    assert.equal(count("1H 21M"), 2);
    now = pool.fiveResetAt;
    assert.ok(!texts().some((s) => ["1H 21M", "OLD", "<1M"].includes(s)));
    dock.close();
  });

  for (const style of ["plain", "amp"]) {
    it(`${style} resumes polling after showing the window or Usage without notifying during render`, async () => {
      resetHerdrStubs({ isChecking: false, exec: async () => ({ code: 0, stdout: '{"accounts":[]}', stderr: "" }) });
      const { window } = await import("herdr");
      const cx = createMockCx();
      const view = style === "plain" ? new OrkMod() : new OrkAmpMod();
      view.startCommandLoop = () => {};
      view.init({ bare: true, role: "usage-dock" }, cx);
      const drain = async () => {
        while (cx.spawned.length) await Promise.all(cx.spawned.splice(0));
      };
      await drain();
      view.mode = "usage";
      let shown = true;
      view.isPanelShown = () => shown;
      // Herdr starts spawned work synchronously, unlike the default stub.
      cx.spawn = (fn) => cx.spawned.push(fn(cx));
      for (const transition of ["window", "panel", "window"]) {
        window().visible = transition !== "window";
        shown = transition !== "panel";
        view.render(cx);
        view.nextPollAt = Infinity;
        view.quotaPolledAtMs = 0;
        window().visible = shown = true;
        const before = getHerdrCalls().exec.length;
        const notify = cx.notify;
        cx.notify = () => assert.fail("redraw during render");
        view.render(cx);
        cx.notify = notify;
        await drain();
        assert.ok(getHerdrCalls().exec.slice(before).some(({ args }) => args.includes("quota")));
        const resumed = getHerdrCalls().exec.length;
        view.quotaPolledAtMs = view.nextPollAt = 0;
        view.pollTimer.fn(cx);
        await drain();
        assert.ok(getHerdrCalls().exec.slice(resumed).some(({ args }) => args.includes("quota")));
      }
      view.close();
    });

    it(`${style} can refresh again after a redraw fails`, async () => {
      resetHerdrStubs();
      const cx = createMockCx();
      const view = style === "plain" ? new OrkMod() : new OrkAmpMod();
      view.init({ bare: true }, cx);
      setChecking(false);
      const notify = cx.notify;
      cx.notify = () => {
        cx.notify = notify;
        throw new Error("redraw failed");
      };
      await assert.rejects(view.refreshAll(cx), /redraw failed/u);
      await view.refreshAll(cx);
      assert.ok(getHerdrCalls().exec.some(({ args }) => args.includes("status")));
      view.close();
    });
  }

  it("cleans whitespace and newlines on ork.focus terminal labels in agentDirectory", () => {
    const { rows } = agentDirectory({
      allSpaces: true,
      terminals: [
        {
          address: "t7",
          state: "live",
          cwd: "/work/web-portal",
          program: { key: "claude", name: "Claude Code", agent: true },
          labels: {
            "ork.session": "s-7",
            "ork.name": "phobos-a7",
            "ork.harness": "claude-code",
            "ork.state": "working",
            "ork.focus": "  accessibility   &\n contrast audit  ",
          },
        },
      ],
      panes: [],
      agents: [{ address: "t7", space: "sp-1", space_name: "web-portal", status: "working" }],
      peers: [],
    });
    assert.equal(rows.length, 1);
    assert.equal(rows[0].task, "accessibility & contrast audit");
  });

  it("uses mail wording instead of mailbox in manifests, fallback errors, and both inspectors", async () => {
    for (const modName of ["ork", "ork-amp"]) {
      const raw = readFileSync(path.join(herdrHome, `mods/${modName}/mod.json`), "utf8");
      const manifest = JSON.parse(raw);
      assert.match(manifest.about, /\bmail\b/iu);
      assert.doesNotMatch(manifest.about, /mailbox/iu);
      for (const entry of manifest.palette) {
        assert.doesNotMatch(entry.words || "", /mailbox/iu);
      }
    }

    const failed = await deliverAgentMessage(
      { orkBin: "/bin/ork" },
      {
        hcFn: async () => ({ code: 1, stdout: "", stderr: "" }),
        execFn: async () => ({ code: 1, stdout: "", stderr: "" }),
        homeDir: "/home/u",
      },
      { shortName: "phobos-a1", session: "s-1", terminal: "t1" },
      "hello",
      { mailOnly: true },
    );
    assert.equal(failed.ok, false);
    assert.equal(failed.message, "Mail delivery failed. Draft kept.");

    const seedWorld = () =>
      resetHerdrStubs({
        isChecking: true,
        props: { bare: true },
        spaces: [{ id: "sp-1", name: "app", folder: "/work/app", active: true, tabs: [] }],
        terminals: [
          {
            address: "t1",
            state: "live",
            cwd: "/work/app",
            program: { key: "claude", name: "Claude Code", agent: true },
            labels: {
              "ork.session": "s-1",
              "ork.name": "phobos-a1",
              "ork.harness": "claude-code",
              "ork.state": "working",
            },
          },
        ],
        panes: [{ pane: "p1", tab: "tab-1", terminal: "t1", status: "working", focused: true }],
        agents: [{ address: "t1", pane: "p1", space: "sp-1", space_name: "app", status: "working" }],
      });

    for (const [ModClass, expectedToggle] of [
      [OrkMod, "Mail only"],
      [OrkAmpMod, "MAIL ONLY"],
    ]) {
      seedWorld();
      const cx = createMockCx();
      const view = new ModClass();
      view.init({ bare: true, mode: "agents" }, cx);
      setChecking(false);
      const row = view.inbox().visible[0];
      view.selectAgent(row);
      view.composing = true;
      view.mailOnly = true;
      const tree = view.render(cx);
      const texts = collectElementTexts(tree).join(" | ");
      const tips = collectAttrValues(tree, "tooltip").join(" | ");
      const a11y = collectAttrValues(tree, "accessibility_label").join(" | ");
      assert.ok(texts.includes(expectedToggle), texts);
      assert.ok(a11y.includes("Mail only"), a11y);
      assert.doesNotMatch(`${texts} ${tips} ${a11y}`, /mailbox/iu);
      view.close();
    }
  });

  // Herdr cuts off a render that takes too long and keeps the old picture until something changes.
  it("reads the look of the agent list once, however many agents it shows", () => {
    const host = globalThis.__HERDR_STUBS__.herdr;
    const { settings, shared } = host;
    const reads = [2, 12].map((count) => {
      const agents = Array.from({ length: count }, (_, i) => (
        { address: "t" + i, pane: "p" + i, space_name: "app", tab_name: "1", status: "working", seq: i }));
      resetHerdrStubs({ agents, props: { part: "agents" } });
      let total = 0;
      host.settings = () => (total++, settings());
      host.shared = (key) => (total++, shared(key));
      try {
        new OrkAmpSide({ part: "agents" }).render(createMockCx());
      } finally {
        Object.assign(host, { settings, shared });
      }
      return total;
    });
    assert.equal(reads[1], reads[0]);
  });

  it("shares Herdr agents.sort and sidebar localStorage keys in ork-amp-side", () => {
    assert.equal(AMP_AGENTS_SORT_KEY, "agents.sort");

    const baseState = {
      isChecking: true,
      shared: { "agents.sort": "grouped" },
      machines: [
        { name: null, layout: "ready" },
        { name: "devbox", layout: "unavailable" },
      ],
      spaces: [
        {
          id: "sp-1",
          name: "core",
          folder: "/work/core",
          active: true,
          tabs: [{ id: "tab-1", index: 1, name: "1", active: true }],
        },
        {
          id: "devbox/sp-2",
          name: "remote",
          folder: "/srv/remote",
          machine: "devbox",
          active: false,
          tabs: [],
        },
      ],
      terminals: [
        { address: "t1", state: "live", cwd: "/work/core", program: { key: "claude", agent: true } },
        {
          address: "t2",
          parent: "t1",
          state: "live",
          cwd: "/work/core",
          program: { key: "claude", agent: true },
        },
      ],
      panes: [{ pane: "p1", tab: "tab-1", terminal: "t1", status: "working", focused: true }],
      agents: [
        {
          address: "t1",
          pane: "p1",
          space: "sp-1",
          space_name: "core",
          tab: "tab-1",
          status: "working",
          focused: true,
        },
      ],
    };

    resetHerdrStubs({ ...baseState, isChecking: false, props: { part: "agents" } });
    globalThis.localStorage.setItem("idle.open", "true");
    const cx = createMockCx();
    const agentsSide = new OrkAmpSide();
    agentsSide.init({ part: "agents" }, cx);
    assert.equal(agentsSide.agents.idleOpen, true);
    const tree = agentsSide.render(cx);

    assert.ok(findElementById(tree, "agent-section-space-sp-1"));
    assert.equal(findElementById(tree, "agent-section-status-working"), null);
    assert.ok(globalThis.localStorage.getItem("agents.changed"));

    const priorityBtn = findElementById(tree, "sheet-agent-sort-priority");
    assert.ok(priorityBtn?.handlers?.on_click);
    priorityBtn.handlers.on_click({}, cx);
    assert.equal(getSharedValue("agents.sort"), "priority");

    const foldBtn = findElementById(tree, "helper-fold-t1");
    assert.ok(foldBtn?.handlers?.on_click);
    foldBtn.handlers.on_click({}, cx);
    assert.deepEqual(JSON.parse(globalThis.localStorage.getItem("helpers.folded")), { t1: true });
    agentsSide.close?.();

    resetHerdrStubs({ ...baseState, props: { part: "spaces" } });
    globalThis.localStorage.setItem("machines.folded", JSON.stringify(["devbox"]));
    globalThis.localStorage.setItem(
      "machines.reconnecting",
      JSON.stringify({ devbox: { busy: true, since: 123 } }),
    );
    const spacesSide = new OrkAmpSide();
    spacesSide.init({ part: "spaces" }, cx);
    assert.equal(spacesSide.spaces.folded.has("devbox"), true);
    assert.deepEqual(spacesSide.spaces.reconnecting.devbox, { busy: false, since: 123 });
    spacesSide.close?.();
  });

  it("shares panel, group, helper-fold, and snooze localStorage keys across Plain and Winamp looks", () => {
    const layoutTree = {
      id: "root",
      children: [{ id: "panel", hidden: false, children: [{ id: "panel-body", active: "ork" }] }],
    };
    resetHerdrStubs({
      shared: { "ork.telemetry": { gateWait: { count: 2, asOf: Math.floor(Date.now() / 1000) } } },
      isChecking: true,
      layout: layoutTree,
      spaces: [
        {
          id: "sp-1",
          name: "app",
          folder: "/work/app",
          active: true,
          tabs: [{ id: "tab-1", index: 1, name: "1", active: true }],
        },
      ],
      terminals: [
        {
          address: "t1",
          state: "live",
          cwd: "/work/app",
          program: { key: "claude", name: "Claude Code", agent: true },
          labels: {
            "ork.session": "s-1",
            "ork.name": "phobos-a1",
            "ork.harness": "claude-code",
            "ork.state": "asking",
            "ork.focus": "Approve schema change",
          },
        },
        {
          address: "t2",
          parent: "t1",
          state: "live",
          cwd: "/work/app",
          program: { key: "codex", name: "Codex", agent: true },
          labels: {
            "ork.session": "s-2",
            "ork.name": "deimos-b2",
            "ork.harness": "codex",
            "ork.state": "working",
          },
        },
      ],
      panes: [{ pane: "p1", tab: "tab-1", terminal: "t1", status: "blocked", focused: true }],
      agents: [
        { address: "t1", pane: "p1", space: "sp-1", space_name: "app", status: "blocked", since: 1000 },
        { address: "t2", pane: "", space: "sp-1", space_name: "app", status: "working", since: 1000 },
      ],
    });

    const cx = createMockCx();
    for (const [Tabs, panel] of [[OrkTabs, "ork"], [OrkAmpTabs, "files"]]) {
      const tabs = new Tabs();
      tabs.init({}, cx);
      setChecking(false);
      assert.match(findElementById(tabs.render(cx), "panel-ork").attrs.tooltip, /2 waiting at the gate/u);
      tabs.savePanel("sp-1", panel);
      assert.deepEqual(JSON.parse(globalThis.localStorage.getItem("ork.panels")), { "sp-1": panel });
      tabs.close();
    }

    const ork = new OrkMod();
    ork.init({ bare: true, mode: "agents" }, cx);
    const orkTree = ork.render(cx);
    const waitingSection = ork.inbox().sections.find((s) => s.id === "waiting");
    const snoozeBtn = findElementById(orkTree, `snooze-${waitingSection.items[0].id}`);
    assert.ok(snoozeBtn?.handlers?.on_click);
    snoozeBtn.handlers.on_click({}, cx);
    ork.toggleGroup(waitingSection, cx);
    assert.ok(globalThis.localStorage.getItem("ork.snoozes"));
    assert.deepEqual(JSON.parse(globalThis.localStorage.getItem("ork.groups")), { waiting: false });
    ork.close();

    const amp = new OrkAmpMod();
    amp.init({ bare: true, mode: "agents" }, cx);
    assert.equal(amp.openGroups.waiting, false);
    const ampSections = amp.inbox().sections;
    assert.ok(ampSections.some((s) => s.id === "snoozed"));
    amp.toggleHelpers(waitingSection.items[0].id, cx);
    assert.deepEqual(JSON.parse(globalThis.localStorage.getItem("ork.foldedHelpers")), [
      waitingSection.items[0].id,
    ]);
    amp.close();
  });

  it("expands the status ticker into live background task summaries for this pane only", () => {
    resetHerdrStubs({
      isChecking: true,
      props: { pane: "p1" },
      spaces: [{ id: "sp-1", name: "app", folder: "/work/app", active: true, tabs: [] }],
      terminals: [
        { address: "t2", state: "live", parent: "t1", labels: { "ork.focus": "Verify capture repair" } },
        { address: "t3", state: "live", parent: "t2", argv: ["ork", "gate", "--", "cargo", "build"] },
        { address: "t4", state: "finished", parent: "t1", name: "old" },
        { address: "remote/t5", state: "live", parent: "remote/t1", name: "other" },
        {
          address: "t1",
          state: "live",
          cwd: "/work/app",
          program: { key: "claude", name: "Claude Code", agent: true },
          labels: {
            "ork.session": "s-1",
            "ork.name": "phobos-claude-opus-4-6-max-a1",
            "ork.harness": "claude-code",
            "ork.model": "claude-opus-4-6",
            "ork.effort": "max",
            "ork.state": "working",
            "ork.focus": "Checking ticker tooltip parity",
          },
        },
      ],
      panes: [{ pane: "p1", tab: "tab-1", terminal: "t1", status: "working", focused: true }],
      agents: [{ address: "t1", pane: "p1", space: "sp-1", space_name: "app", status: "working" }],
    });

    const cx = createMockCx();
    const pane = new OrkAmpPane();
    pane.init({ pane: "p1" }, cx);
    setChecking(false);
    pane.barWidth = 720;
    pane.barHeight = 54;

    const collapsedTicker = findElementById(pane.render(cx), "amp-ticker-p1");
    assert.ok(collapsedTicker);
    const attrKeys = Object.keys(collapsedTicker.attrs);
    const collapsedCursorIdx = attrKeys.indexOf("cursor_pointer");
    const collapsedTipIdx = attrKeys.indexOf("tooltip");
    assert.ok(collapsedCursorIdx !== -1 && collapsedTipIdx > collapsedCursorIdx);
    assert.equal(collapsedTicker.attrs.tooltip, "Click to expand status");

    assert.equal(Boolean(findElementById(collapsedTicker, "amp-job-p1-t2")), false);
    pane.barHeight = 104;
    const expandedTicker = findElementById(pane.render(cx), "amp-ticker-p1");
    assert.equal(expandedTicker.attrs.tooltip, "Click to collapse status");
    const titles = collectElementTexts(expandedTicker);
    assert.ok(titles.includes("Verify capture repair") && titles.includes("Build Rust project"));
    assert.ok(!titles.includes("Old") && !titles.includes("Other"));
    findElementById(expandedTicker, "amp-job-p1-t3").handlers.on_click({}, cx);
    assert.deepEqual(getHerdrCalls().run.at(-1), { name: "terminal.peek", args: { terminal: "t3" } });
    pane.close();
  });
});

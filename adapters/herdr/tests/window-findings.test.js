// Regression tests for the five faults observed in the running Herdr application.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, before, describe, it } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

import { deliverAgentMessage } from "../shared/controller.js";
import { subAgentsOf } from "../shared/subagents.js";
import {
  collectElementTexts,
  createMockCx,
  getHerdrCalls,
  resetHerdrStubs,
  setChecking,
} from "./helpers/herdr-stubs.js";

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const ADAPTER_DIR = path.resolve(TEST_DIR, "..");
const INSTALL_SH = path.join(ADAPTER_DIR, "install.sh");

function walkTree(node, matchFn) {
  if (!node || typeof node !== "object") return null;
  const items = Array.isArray(node) ? node : (!matchFn(node) && node.childrenList) || null;
  if (!items) return matchFn(node) ? node : null;
  for (const child of items) {
    const hit = walkTree(child, matchFn);
    if (hit) return hit;
  }
  return null;
}

const findElementById = (node, id) => walkTree(node, (n) => n.elementId === id);
const findNodeWithChildText = (node, text) => walkTree(node, (n) => (n.childrenList || []).includes(text));
const findParentOfId = (node, id) =>
  walkTree(node, (n) => (n.childrenList || []).some((c) => c && typeof c === "object" && c.elementId === id));

function collectAttrValues(node, attrName, out = []) {
  if (!node || typeof node !== "object") return out;
  if (Array.isArray(node)) {
    for (const item of node) collectAttrValues(item, attrName, out);
    return out;
  }
  if (node.attrs && attrName in node.attrs) out.push(node.attrs[attrName]);
  for (const child of node.childrenList || []) collectAttrValues(child, attrName, out);
  return out;
}

describe("running Herdr window findings", () => {
  let tempRoot;
  let herdrHome;
  let fakeOrk;
  let OrkMod;
  let OrkAmpMod;
  let Toggle;

  before(async () => {
    tempRoot = mkdtempSync(path.join(tmpdir(), "ork-herdr-window-findings-"));
    herdrHome = path.join(tempRoot, "herdr-home");
    fakeOrk = path.join(tempRoot, "bin", "ork");
    execFileSync("mkdir", ["-p", path.dirname(fakeOrk)]);
    writeFileSync(fakeOrk, "#!/bin/sh\nexit 0\n");
    chmodSync(fakeOrk, 0o755);
    execFileSync("sh", [INSTALL_SH, "--ork", fakeOrk], {
      env: { ...process.env, HERDR_APP_HOME: herdrHome },
    });
    const loadMod = async (modName) =>
      (await import(pathToFileURL(path.join(herdrHome, `mods/${modName}/main.js`)).href)).default;
    OrkMod = await loadMod("ork");
    OrkAmpMod = await loadMod("ork-amp");
    ({ Toggle } = await import("gpui-base"));
  });

  after(() => {
    if (tempRoot) rmSync(tempRoot, { recursive: true, force: true });
  });

  it("filters Claude Code background shells from records while keeping real sub-agents and other apps", () => {
    const exampleRecords = {
      a66d7b37853113c81: { app: "claude-code", state: "working", title: "Map the cache module" },
      b03elzcmj: { app: "claude-code", state: "working", title: "npm run watch" },
      xupga820q: { app: "claude-code", state: "working", title: "Check the logs" },
    };

    const knownSubs = subAgentsOf(
      { id: "sess-1", agents: [{ id: "a66d7b37853113c81" }, { id: "a1111111111111111" }] },
      { records: exampleRecords },
    );
    assert.deepEqual(knownSubs.map((s) => ({ id: s.id, task: s.task })), [
      { id: "a66d7b37853113c81", task: "Map the cache module" },
      { id: "a1111111111111111", task: "" },
    ]);

    const loneAgentSubs = subAgentsOf(
      { id: "sess-2", agents: [{ id: "a2222222222222222" }] },
      { records: { b03elzcmj: { app: "claude-code", state: "working", title: "npm run watch" } } },
    );
    assert.deepEqual(loneAgentSubs.map((s) => ({ id: s.id, task: s.task })), [
      { id: "a2222222222222222", task: "" },
    ]);

    const unknownSessionSubs = subAgentsOf(null, { records: exampleRecords });
    assert.deepEqual(unknownSessionSubs.map((s) => ({ id: s.id, task: s.task })), [
      { id: "a66d7b37853113c81", task: "Map the cache module" },
    ]);

    const mixedSubs = subAgentsOf(
      { id: "sess-3", agents: [{ id: "custom-id" }, { id: "subagent-pref-id" }] },
      {
        records: {
          "subagent-custom-id": { app: "claude-code", state: "working", title: "Matched with prefix" },
          "pref-id": { app: "claude-code", state: "working", title: "Matched stripped prefix" },
          b03elzcmj: { app: "claude-code", state: "working", title: "npm run watch" },
          "codex-bg": { app: "codex", state: "working", title: "Codex helper" },
          "plain-rec": { state: "working", title: "No app field" },
        },
      },
    );
    assert.deepEqual(mixedSubs.map((s) => ({ id: s.id, task: s.task })), [
      { id: "custom-id", task: "Matched with prefix" },
      { id: "pref-id", task: "Matched stripped prefix" },
      { id: "codex-bg", task: "Codex helper" },
      { id: "plain-rec", task: "No app field" },
    ]);
  });

  it("names a sub-agent without name and kind 'sub-agent' in both looks and never shows raw ids", async () => {
    const records = {
      a66d7b37853113c81: { app: "claude-code", state: "working", title: "Map the cache module" },
      b03elzcmj: { app: "claude-code", state: "working", title: "npm run watch" },
      xupga820q: { app: "claude-code", state: "working", title: "Check the logs" },
    };
    const labels = {
      "ork.session": "sess-unknown",
      "ork.name": "phobos-a1",
      "ork.harness": "claude-code",
      "ork.state": "working",
    };
    const program = { key: "claude", name: "Claude Code", agent: true };
    const seed = () =>
      resetHerdrStubs({
        isChecking: true,
        spaces: [{ id: "sp-1", name: "app", folder: "/work/app", active: true, tabs: [] }],
        terminals: [{ address: "t1", state: "live", cwd: "/work/app", status: "working", program, records, labels }],
        panes: [{ pane: "p1", tab: "tab-1", terminal: "t1", status: "working", focused: true }],
        agents: [{ address: "t1", pane: "p1", space: "sp-1", space_name: "app", status: "working" }],
        exec: async (_bin, args) => ({
          code: 0,
          stdout: JSON.stringify(args[0] === "quota" ? { accounts: [] } : { sessions: [], runs: [] }),
          stderr: "",
        }),
      });

    seed();
    const cx = createMockCx();
    const ork = new OrkMod();
    ork.init({ bare: true, mode: "agents" }, cx);
    setChecking(false);
    await ork.refreshAll(cx);
    const plainParent = ork.inbox().visible[0];
    assert.equal(plainParent.subAgents.length, 1);
    ork.selectAgent(plainParent);
    const plainText = collectElementTexts(ork.render(cx)).join(" | ");
    assert.ok(plainText.includes("sub-agent · Map the cache module"), plainText);
    assert.ok(plainText.includes("1 sub-agent"), plainText);
    assert.doesNotMatch(plainText, /a66d7b37853113c81|b03elzcmj|xupga820q|npm run watch/iu);
    ork.close();

    seed();
    const amp = new OrkAmpMod();
    amp.init({ bare: true, mode: "agents" }, cx);
    setChecking(false);
    amp.deckWidth = 360;
    amp.deckHeight = 600;
    await amp.refreshAll(cx);
    const ampParent = amp.inbox().rows.find((r) => r.terminal === "t1");
    assert.equal(ampParent.subAgents.length, 1);
    assert.equal(ampParent.subAgents[0].shortName, "sub-agent");
    assert.equal(ampParent.subAgents[0].fullName, "sub-agent");
    const ampTree = amp.render(cx);
    const ampText = collectElementTexts(ampTree).join(" | ");
    const ampTips = collectAttrValues(ampTree, "tooltip").join(" | ");
    assert.ok(ampText.includes("1 SUB") && ampText.includes("SUB-AGENT"), ampText);
    assert.ok(ampText.includes("Map the cache module"), ampText);
    assert.doesNotMatch(`${ampText} ${ampTips}`, /a66d7b37853113c81|b03elzcmj|xupga820q|npm run watch/iu);
    amp.close();
  });

  it("types directly into done and idle terminals locally and remotely, and falls back cleanly on refusal", async () => {
    const view = { orkBin: "/bin/ork" };
    const runCase = async ({ address, machine = null, status, hcCode, session = "sess-1" }) => {
      const hcCalls = [];
      const orkCalls = [];
      const labels = session ? { "ork.session": session } : {};
      const res = await deliverAgentMessage(
        view,
        {
          hcFn: async (args) => (hcCalls.push(args), { code: hcCode, stdout: "", stderr: "" }),
          execFn: async (_b, args) => (orkCalls.push(args), { code: 0, stdout: "mailed ok\n", stderr: "" }),
          homeDir: "/home/u",
          terminalsFn: () => [{ address, status, labels }],
        },
        { shortName: "phobos", session, terminal: address, machine },
        "Next step",
      );
      return { res, hcCalls, orkCalls };
    };

    const localDoneOk = await runCase({ address: "t12", status: "done", hcCode: 0 });
    assert.equal(localDoneOk.res.ok, true);
    assert.deepEqual(localDoneOk.hcCalls, [["send", "--json", "--", "t12", "Next step"]]);
    assert.deepEqual(localDoneOk.orkCalls, []);

    const localDoneRefused = await runCase({ address: "t12", status: "done", hcCode: 1 });
    assert.equal(localDoneRefused.res.ok, true);
    assert.deepEqual(localDoneRefused.hcCalls, [["send", "--json", "--", "t12", "Next step"]]);
    assert.deepEqual(localDoneRefused.orkCalls, [["mail", "send", "--to", "sess-1", "Next step"]]);

    const remoteDoneOk = await runCase({ address: "machine/t7", machine: "machine", status: "done", hcCode: 0, session: "" });
    assert.equal(remoteDoneOk.res.ok, true);
    assert.deepEqual(remoteDoneOk.hcCalls, [["send", "--json", "--", "machine/t7", "Next step"]]);
    assert.deepEqual(remoteDoneOk.orkCalls, []);

    const remoteDoneRefused = await runCase({ address: "machine/t7", machine: "machine", status: "done", hcCode: 1, session: "" });
    assert.deepEqual(remoteDoneRefused.res, { ok: false, message: "Agent busy. Open the session to respond." });
    assert.deepEqual(remoteDoneRefused.hcCalls, [["send", "--json", "--", "machine/t7", "Next step"]]);
    assert.deepEqual(remoteDoneRefused.orkCalls, []);

    for (const st of ["idle", "working", "blocked"]) {
      const hcCode = st === "idle" ? 0 : 1;
      const local = await runCase({ address: "t12", status: st, hcCode });
      assert.deepEqual(
        local.hcCalls,
        st === "idle" ? [["send", "--if", "idle", "--json", "--", "t12", "Next step"]] : [],
      );
      assert.deepEqual(local.orkCalls, st === "idle" ? [] : [["mail", "send", "--to", "sess-1", "Next step"]]);

      const remote = await runCase({ address: "machine/t7", machine: "machine", status: st, hcCode, session: "" });
      assert.deepEqual(
        remote.hcCalls,
        st === "idle" ? [["send", "--if", "idle", "--json", "--", "machine/t7", "Next step"]] : [],
      );
      assert.deepEqual(remote.orkCalls, []);
      assert.equal(remote.res.ok, st === "idle");
      if (st !== "idle") assert.equal(remote.res.message, "Agent busy. Open the session to respond.");
    }

    const withoutListCalls = [];
    const withoutListOrk = [];
    const withoutListRes = await deliverAgentMessage(
      view,
      {
        hcFn: async (args) => (withoutListCalls.push(args), { code: 0, stdout: "", stderr: "" }),
        execFn: async (_b, args) => (withoutListOrk.push(args), { code: 0, stdout: "", stderr: "" }),
        homeDir: "/home/u",
      },
      { shortName: "phobos", session: "sess-1", terminal: "t12", status: "done" },
      "Fallback check",
    );
    assert.equal(withoutListRes.ok, false);
    assert.deepEqual(withoutListCalls, []);
    assert.deepEqual(withoutListOrk, []);

    const program = { key: "claude", name: "Claude Code", agent: true };
    const labels = { "ork.session": "s-12", "ork.name": "phobos-a1", "ork.harness": "claude-code" };
    for (const ModClass of [OrkMod, OrkAmpMod]) {
      resetHerdrStubs({
        isChecking: true,
        spaces: [{ id: "sp-1", name: "app", folder: "/work/app", active: true, tabs: [] }],
        terminals: [{ address: "t12", state: "live", cwd: "/work/app", status: "done", program, labels }],
        panes: [{ pane: "p1", tab: "tab-1", terminal: "t12", status: "done", focused: true }],
        agents: [{ address: "t12", pane: "p1", space: "sp-1", space_name: "app", status: "done" }],
      });
      const cx = createMockCx();
      const mod = new ModClass();
      mod.init({ bare: true }, cx);
      setChecking(false);
      mod.selectAgent(mod.inbox().visible[0]);
      mod.composing = true;
      mod.inboxInput.set_value("Looks good");
      mod.sendAgentMessage(cx);
      await Promise.all(cx.spawned);
      assert.deepEqual(getHerdrCalls().hc, [["send", "--json", "--", "t12", "Looks good"]]);
      mod.close();
    }
  });

  it("shows Follow only for runs without a terminal in both looks and keeps the plain card open arrow", async () => {
    const nowSec = Math.floor(Date.now() / 1000);
    const statusJson = {
      sessions: [],
      runs: [
        { id: 10, kind: "run", harness: "codex", model: "gpt-6-sol", directory: "/work/app", started: nowSec - 10 },
        { id: 11, kind: "run", harness: "codex", model: "gpt-6-sol", directory: "/work/app", started: nowSec - 9 },
      ],
    };
    const program = { key: "codex", name: "Codex", agent: true };
    const labels = { "ork.run": "10", "ork.harness": "codex", "ork.state": "working" };
    const seed = () =>
      resetHerdrStubs({
        isChecking: true,
        spaces: [{ id: "sp-1", name: "app", folder: "/work/app", active: true, tabs: [] }],
        terminals: [{ address: "t10", state: "live", cwd: "/work/app", status: "working", program, labels }],
        panes: [],
        agents: [],
        exec: async (_bin, args) => ({
          code: 0,
          stdout: JSON.stringify(args[0] === "status" ? statusJson : { accounts: [] }),
          stderr: "",
        }),
      });

    seed();
    const cx = createMockCx();
    const ork = new OrkMod();
    ork.init({ allSpaces: true }, cx);
    setChecking(false);
    await ork.refreshAll(cx);
    const plainWithTerm = ork.inbox().visible.find((r) => r.runId === 10);
    const plainNoTerm = ork.inbox().visible.find((r) => r.runId === 11);
    assert.equal(plainWithTerm.terminal, "t10");
    assert.equal(plainNoTerm.terminal, "");

    ork.selectAgent(plainWithTerm);
    const plainWithTermTree = ork.render(cx);
    assert.equal(findElementById(plainWithTermTree, "act-follow"), null);
    assert.ok(findElementById(plainWithTermTree, "compose") && findElementById(plainWithTermTree, "act-peek"));
    assert.ok(findElementById(plainWithTermTree, "more-actions"));
    const plainSessionBtn = findElementById(plainWithTermTree, `session-${plainWithTerm.id}`);
    assert.deepEqual(collectElementTexts(plainSessionBtn), ["run 10", "↗"]);
    plainSessionBtn.handlers.on_click({}, cx);
    assert.deepEqual(getHerdrCalls().run.at(-1), { name: "agent.focus", args: { terminal: "t10" } });

    ork.selectAgent(plainNoTerm);
    const plainNoTermTree = ork.render(cx);
    const plainFollowBtn = findElementById(plainNoTermTree, "act-follow");
    assert.equal(plainFollowBtn?.attrs.tooltip, "Watch run 11 in a terminal");
    assert.ok(findElementById(plainNoTermTree, "compose"));
    assert.equal(findElementById(plainNoTermTree, "act-peek"), null);
    plainFollowBtn.handlers.on_click({}, cx);
    assert.deepEqual(getHerdrCalls().run.at(-1), {
      name: "terminal.open",
      args: { argv: [fakeOrk, "run", "follow", "11"], folder: "/work/app", place: "tab" },
    });
    ork.close();

    seed();
    const amp = new OrkAmpMod();
    amp.init({ bare: true, allSpaces: true }, cx);
    setChecking(false);
    amp.deckWidth = 300;
    amp.deckHeight = 600;
    await amp.refreshAll(cx);

    amp.selectAgent(amp.inbox().visible.find((r) => r.runId === 10));
    const ampWithTermTree = amp.render(cx);
    assert.ok(findElementById(ampWithTermTree, "act-open") && findElementById(ampWithTermTree, "act-peek"));
    assert.equal(findElementById(ampWithTermTree, "act-follow"), null);
    assert.ok(findElementById(ampWithTermTree, "compose") && findElementById(ampWithTermTree, "more-actions"));

    amp.selectAgent(amp.inbox().visible.find((r) => r.runId === 11));
    const ampNoTermTree = amp.render(cx);
    assert.equal(findElementById(ampNoTermTree, "act-open"), null);
    assert.equal(findElementById(ampNoTermTree, "act-peek"), null);
    assert.equal(findElementById(ampNoTermTree, "act-follow")?.attrs.tooltip, "Watch run 11 in a terminal");
    assert.ok(findElementById(ampNoTermTree, "compose") && findElementById(ampNoTermTree, "more-actions"));
    amp.close();
  });

  it("wraps the Winamp notice up to three lines with a full-text tooltip and top-right dismiss button", () => {
    resetHerdrStubs({ isChecking: true });
    const cx = createMockCx();
    const amp = new OrkAmpMod();
    amp.init({ bare: true }, cx);
    amp.deckWidth = 300;
    amp.deckHeight = 520;
    const notice = "critel-shop-d5 was idle, and this command could not wake it: local socket unavailable on host";
    amp.setBanner(notice, "blocked");

    const tree = amp.render(cx);
    const textNode = findNodeWithChildText(tree, notice);
    assert.ok(textNode);
    assert.equal("truncate" in textNode.attrs, false);
    assert.equal(textNode.attrs.whitespace_normal, true);
    assert.equal(textNode.attrs.line_height, "16px");
    assert.equal(textNode.attrs.max_h, 48);
    assert.equal(textNode.attrs.overflow_hidden, true);
    assert.equal(textNode.attrs.flex_1, true);
    assert.equal(textNode.attrs.min_w, 0);
    assert.equal(textNode.attrs.tooltip, notice);

    const dismissBtn = findElementById(tree, "banner-dismiss");
    assert.equal(dismissBtn?.attrs.size, 28);
    assert.equal(dismissBtn?.attrs.flex_none, true);
    assert.equal(dismissBtn?.attrs.self_start, true);
    amp.close();
  });

  it("forbids tooltip on Toggle in stubs and places mail-only and usage-dock-toggle hints on wrappers", () => {
    assert.throws(
      () => Toggle.new("bad-toggle").tooltip("never works"),
      /`tooltip` is not wired on a Toggle.*Wrap it and write `tooltip` on the wrapper/u,
    );

    const program = { key: "claude", name: "Claude Code", agent: true };
    const labels = { "ork.session": "s-1", "ork.name": "phobos-a1", "ork.harness": "claude-code" };
    resetHerdrStubs({
      isChecking: true,
      spaces: [{ id: "sp-1", name: "app", folder: "/work/app", active: true, tabs: [] }],
      terminals: [{ address: "t1", state: "live", cwd: "/work/app", status: "working", program, labels }],
      panes: [{ pane: "p1", tab: "tab-1", terminal: "t1", status: "working", focused: true }],
      agents: [{ address: "t1", pane: "p1", space: "sp-1", space_name: "app", status: "working" }],
    });

    const cx = createMockCx();
    const amp = new OrkAmpMod();
    amp.init({ bare: true, mode: "agents" }, cx);
    setChecking(false);
    amp.selectAgent(amp.inbox().visible[0]);
    amp.composing = true;
    amp.mailOnly = false;

    let tree = amp.render(cx);
    const mailToggle = findElementById(tree, "mail-only");
    let mailWrap = findParentOfId(tree, "mail-only");
    assert.ok(mailToggle && mailWrap && mailWrap.tag === "div");
    assert.equal("tooltip" in mailToggle.attrs, false);
    assert.equal(mailWrap.attrs.w_full, true);
    assert.equal(mailWrap.attrs.h, 20);
    assert.equal(mailWrap.attrs.flex_none, true);
    assert.equal(
      mailWrap.attrs.tooltip,
      "Submits to an idle terminal; otherwise delivers via mail (can wake the agent).",
    );

    amp.mailOnly = true;
    tree = amp.render(cx);
    mailWrap = findParentOfId(tree, "mail-only");
    assert.equal(mailWrap.attrs.tooltip, "Sends via mail only (may wake the agent).");
    amp.close();

    resetHerdrStubs({ isChecking: true, props: { bare: true, role: "usage-dock" } });
    const dock = new OrkAmpMod();
    dock.init({ bare: true, role: "usage-dock" }, cx);
    setChecking(false);
    dock.deckWidth = 900;
    dock.deckHeight = 44;

    let dockTree = dock.render(cx);
    const dockToggle = findElementById(dockTree, "usage-dock-toggle");
    let dockWrap = findParentOfId(dockTree, "usage-dock-toggle");
    assert.ok(dockToggle && dockWrap && dockWrap.tag === "div");
    assert.equal("tooltip" in dockToggle.attrs, false);
    assert.equal(dockWrap.attrs.relative, true);
    assert.equal(dockWrap.attrs.flex_none, true);
    assert.equal(dockWrap.attrs.w, 34);
    assert.equal(dockWrap.attrs.h, 34);
    assert.equal(dockWrap.attrs.tooltip, "Open quota monitor");

    dock.toggleUsageDock(true, cx);
    dock.deckHeight = 320;
    dockTree = dock.render(cx);
    dockWrap = findParentOfId(dockTree, "usage-dock-toggle");
    assert.equal(dockWrap.attrs.tooltip, "Close quota monitor");
    dock.close();
  });
});

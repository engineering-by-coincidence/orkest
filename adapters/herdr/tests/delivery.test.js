// Tests for session-identity verification before typing, draft retention on mail failure,
// and worker steering waiting vs failure messages in both Plain and Winamp Herdr mods.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, before, describe, it } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

import { deliverAgentMessage, resolveSelectedRow, sameSessionRow } from "../shared/controller.js";
import { collectElementTexts, createMockCx, getHerdrCalls, resetHerdrStubs, setChecking } from "./helpers/herdr-stubs.js";

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const ADAPTER_DIR = path.resolve(TEST_DIR, "..");
const INSTALL_SH = path.join(ADAPTER_DIR, "install.sh");

describe("Herdr session delivery and worker steering safety", () => {
  let tempRoot;
  let herdrHome;
  let OrkMod;
  let OrkAmpMod;

  before(async () => {
    tempRoot = mkdtempSync(path.join(tmpdir(), "ork-herdr-delivery-"));
    herdrHome = path.join(tempRoot, "herdr-home");
    const fakeOrk = path.join(tempRoot, "bin", "ork");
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
  });

  after(() => {
    if (tempRoot) rmSync(tempRoot, { recursive: true, force: true });
  });

  it("re-checks ork.session and idle state right before typing, mailing instead on mismatch", async () => {
    const view = { orkBin: "/bin/ork" };
    const callWith = async (terminalsList, mailCode = 0, rowOverrides = {}) => {
      const hcCalls = [];
      const orkCalls = [];
      const res = await deliverAgentMessage(
        view,
        {
          hcFn: async (args) => (hcCalls.push(args), { code: 0, stdout: "", stderr: "" }),
          execFn: async (_bin, args) => (
            orkCalls.push(args),
            { code: mailCode, stdout: mailCode === 0 ? "mailed\n" : "", stderr: "" }
          ),
          homeDir: "/home/u",
          terminalsFn: terminalsList ? () => terminalsList : undefined,
        },
        { shortName: "phobos", session: "sess-1", terminal: "t12", ...rowOverrides },
        "Sensitive follow-up",
      );
      return { res, hcCalls, orkCalls };
    };

    // Matching done terminal types without --if; matching idle terminal types with --if idle.
    const doneOk = await callWith([{ address: "t12", status: "done", labels: { "ork.session": "sess-1" } }]);
    assert.equal(doneOk.res.ok, true);
    assert.deepEqual(doneOk.hcCalls, [["send", "--json", "--", "t12", "Sensitive follow-up"]]);
    assert.deepEqual(doneOk.orkCalls, []);

    const idleOk = await callWith([{ address: "t12", status: "idle", labels: { "ork.session": "sess-1" } }]);
    assert.equal(idleOk.res.ok, true);
    assert.deepEqual(idleOk.hcCalls, [["send", "--if", "idle", "--json", "--", "t12", "Sensitive follow-up"]]);
    assert.deepEqual(idleOk.orkCalls, []);

    // Another session now occupies t12 -> never types into t12, sends mail to sess-1.
    const swapped = await callWith([{ address: "t12", status: "idle", labels: { "ork.session": "sess-2" } }]);
    assert.equal(swapped.res.ok, true);
    assert.deepEqual(swapped.hcCalls, []);
    assert.deepEqual(swapped.orkCalls, [["mail", "send", "--to", "sess-1", "Sensitive follow-up"]]);

    // Session label cleared (shell prompt) and mail fails -> never types, fails and keeps draft.
    const clearedFail = await callWith([{ address: "t12", status: "idle", labels: {} }], 1);
    assert.equal(clearedFail.res.ok, false);
    assert.deepEqual(clearedFail.hcCalls, []);
    assert.deepEqual(clearedFail.orkCalls, [["mail", "send", "--to", "sess-1", "Sensitive follow-up"]]);

    // Without a list of terminals -> nothing is sent and ok is false so the draft stays.
    const unverified = await callWith(null, 0);
    assert.equal(unverified.res.ok, false);
    assert.deepEqual(unverified.hcCalls, []);
    assert.deepEqual(unverified.orkCalls, []);

    // Done terminal whose ork.state label says working -> not idle, sends mail instead.
    const doneButWorking = await callWith([
      { address: "t12", status: "done", labels: { "ork.session": "sess-1", "ork.state": "working" } },
    ]);
    assert.equal(doneButWorking.res.ok, true);
    assert.deepEqual(doneButWorking.hcCalls, []);
    assert.deepEqual(doneButWorking.orkCalls, [["mail", "send", "--to", "sess-1", "Sensitive follow-up"]]);

    // Remote terminal whose session changed -> refuses to type into wrong session.
    const remoteSwapped = await callWith(
      [{ address: "devbox/t7", machine: "devbox", status: "idle", labels: { "ork.session": "sess-2" } }],
      0,
      { terminal: "devbox/t7", machine: "devbox", session: "sess-1" },
    );
    assert.equal(remoteSwapped.res.ok, false);
    assert.match(remoteSwapped.res.message, /Session changed/u);
    assert.deepEqual(remoteSwapped.hcCalls, []);
  });

  it("uses a saved selection only when both rows share a non-empty ork.session, and keeps draft on mail failure", async () => {
    assert.equal(sameSessionRow({ session: "sess-1" }, { session: "sess-1" }), true);
    assert.equal(sameSessionRow({ session: "sess-1" }, { session: "sess-2" }), false);
    assert.equal(sameSessionRow({ session: "" }, { session: "" }), false);
    assert.equal(sameSessionRow({}, {}), false);
    assert.equal(
      resolveSelectedRow(
        { inboxSelection: () => undefined, selectedRow: { key: "k1", session: "" } },
        { rows: [{ key: "k2", session: "" }] },
      ),
      null,
    );

    const program = { key: "claude", name: "Claude Code", agent: true };
    const statusJson = {
      sessions: [
        {
          id: "sess-1",
          name: "phobos-a1",
          harness: "claude-code",
          directory: "/work/app",
          state: "idle",
          since: 1000,
        },
      ],
      runs: [],
    };
    for (const ModClass of [OrkMod, OrkAmpMod]) {
      const terminals = [
        {
          address: "t12",
          state: "live",
          cwd: "/work/app",
          status: "idle",
          program,
          labels: { "ork.session": "sess-1", "ork.name": "phobos-a1", "ork.harness": "claude-code" },
        },
      ];
      resetHerdrStubs({
        isChecking: true,
        spaces: [{ id: "sp-1", name: "app", folder: "/work/app", active: true, tabs: [] }],
        terminals,
        panes: [{ pane: "p1", tab: "tab-1", terminal: "t12", status: "idle", focused: true }],
        agents: [{ address: "t12", pane: "p1", space: "sp-1", space_name: "app", status: "idle" }],
        exec: async (_bin, args) => {
          if (args[0] === "mail") return { code: 1, stdout: "", stderr: "no recipient sess-1" };
          return { code: 0, stdout: JSON.stringify(statusJson), stderr: "" };
        },
      });
      const cx = createMockCx();
      const mod = new ModClass();
      mod.init({ bare: true }, cx);
      setChecking(false);
      await mod.refreshAll(cx);
      const row = mod.inbox().visible.find((r) => r.session === "sess-1");
      mod.selectAgent(row);
      mod.composing = true;
      mod.inboxInput.set_value("Keep this draft");
      mod.drafts?.set(row.key, { text: "Keep this draft" });

      // Another conversation takes over t12 while sess-1 remains an open session in status.
      terminals[0].labels = { "ork.session": "sess-other", "ork.name": "deimos-b2" };
      mod.sendAgentMessage(cx);
      await Promise.all(cx.spawned);

      assert.deepEqual(getHerdrCalls().hc, []);
      assert.equal(mod.composing, true);
      assert.equal(mod.inboxInput.value(), "Keep this draft");
      assert.equal(mod.bannerTone || mod.bannerKind || "blocked", "blocked");
      assert.match(mod.bannerText, /no recipient sess-1/u);
      mod.close();
    }
  });

  it("shows still-waiting only when ork reports it, uses a 15s timeout, and keeps draft on exec exceptions", async () => {
    const view = { orkBin: "/bin/ork" };
    const runRow = { kind: "run", runId: 4, shortName: "run 4" };
    const seenTimeouts = [];

    const cliWaiting = await deliverAgentMessage(
      view,
      {
        hcFn: async () => ({ code: 0 }),
        execFn: async (_bin, _args, opts) => {
          seenTimeouts.push(opts?.timeout);
          return {
            code: 0,
            stdout: "",
            stderr: "run 4: the agent is being interrupted, and gets this when it goes on\n",
          };
        },
        homeDir: "/home/u",
      },
      runRow,
      "Take care",
    );
    assert.equal(cliWaiting.ok, true);
    assert.deepEqual(seenTimeouts, [15_000]);
    assert.match(cliWaiting.message, /the agent is being interrupted, and gets this when it goes on/u);

    const execThrew = await deliverAgentMessage(
      view,
      {
        hcFn: async () => ({ code: 0 }),
        execFn: async () => {
          throw new Error("ENOENT");
        },
        homeDir: "/home/u",
      },
      runRow,
      "Take care",
    );
    assert.equal(execThrew.ok, false);
    assert.doesNotMatch(execThrew.message, /still waiting/iu);
    assert.match(execThrew.message, /No answer from ork; it may or may not arrive/u);

    const spawnFailed = await deliverAgentMessage(
      view,
      {
        hcFn: async () => ({ code: 0 }),
        execFn: async () => ({
          code: 1,
          stdout: "",
          stderr: "error: run 4 failed: could not start it: No such file\n",
        }),
        homeDir: "/home/u",
      },
      runRow,
      "Take care",
    );
    assert.equal(spawnFailed.ok, false);
    assert.match(spawnFailed.message, /could not start it/u);

    // End-to-end in both mods: an exec exception keeps the draft and shows no-answer banner.
    const nowSec = Math.floor(Date.now() / 1000);
    const statusJson = {
      sessions: [],
      runs: [{ id: 4, kind: "run", harness: "codex", model: "gpt-6-sol", directory: "/work/app", started: nowSec }],
    };
    for (const ModClass of [OrkMod, OrkAmpMod]) {
      resetHerdrStubs({
        isChecking: true,
        spaces: [{ id: "sp-1", name: "app", folder: "/work/app", active: true, tabs: [] }],
        terminals: [],
        panes: [],
        agents: [],
        exec: async (_bin, args) => {
          if (args[0] === "run" && args[1] === "steer") throw new Error("spawn ork ENOENT");
          return { code: 0, stdout: JSON.stringify(statusJson), stderr: "" };
        },
      });
      const cx = createMockCx();
      const mod = new ModClass();
      mod.init({ allSpaces: true }, cx);
      setChecking(false);
      await mod.refreshAll(cx);
      const row = mod.inbox().visible.find((r) => r.runId === 4);
      mod.selectAgent(row);
      mod.composing = true;
      mod.inboxInput.set_value("Keep steer draft");
      mod.drafts?.set(row.key, { text: "Keep steer draft" });

      mod.sendAgentMessage(cx);
      await Promise.all(cx.spawned);

      assert.equal(mod.composing, true);
      assert.equal(mod.inboxInput.value(), "Keep steer draft");
      assert.equal(mod.bannerTone || mod.bannerKind || "blocked", "blocked");
      assert.match(mod.bannerText, /No answer from ork; it may or may not arrive/u);
      mod.close();
    }
  });

  it("shows coordination across projects and opens the exact inspector without losing drafts", async () => {
    const base = { harness: "codex", worktree: "/repo", project: "/repo/.git", branch: "main", state: "working" };
    const sessions = [
      { ...base, id: "one", focus: "Fix storage" },
      { ...base, id: "two", focus: "Check indexing", directory: "/repo/src" },
      { ...base, id: "other", worktree: "/tmp/other", focus: "Isolated work" },
      { ...base, id: "silent", state: "idle", focus: "Inactive work" },
      { ...base, id: "ask", state: "asking", focus: "Confirm import" },
    ];
    const queue = [1, 2, 3, 4].map((pid) => ({
      holder: { pid, command: "build " + pid, directory: "/tmp/other" }, reason: "low memory", since: 920 + pid,
    }));
    const gate = {
      is_taken: true, holder: { command: "cargo test" }, companion: { command: "node --test" }, queue,
      recent: { runs: 4, failures: 1, joined: 2, wait_ms: 13000, run_ms: 120000,
        last: { finished: 999, success: false, wait_ms: 8000, run_ms: 1200 } },
    };
    for (const Mod of [OrkMod, OrkAmpMod]) {
      resetHerdrStubs({
        isChecking: true,
        spaces: [{ id: "sp", name: "elsewhere", folder: "/elsewhere", active: true, tabs: [] }],
        exec: async (_bin, args) => ({
          code: 0, stdout: JSON.stringify(args[0] === "status" ? { sessions, gate, now: 1000 } : { accounts: [] }),
        }),
      });
      const cx = createMockCx();
      const view = new Mod();
      view.init({ bare: true }, cx);
      const text = () => collectElementTexts(view.render(cx)).join(" | ");
      const find = (node, id) => node.elementId === id ? node
        : node.childrenList?.filter(Boolean).map((child) => find(child, id)).find(Boolean);
      const click = (id) => find(view.render(cx), id).handlers.on_click({ stop_propagation() {} }, cx);
      assert.ok(text().includes("Reading Orkest status"));
      setChecking(false);
      await view.refreshAll(cx);
      const shown = text();
      assert.match(shown, /Coordination.*All spaces/iu);
      assert.doesNotMatch(shown, /\b(?:Message|New)\b/iu);
      assert.ok(find(view.render(cx), "coord-refresh"));
      assert.doesNotMatch(shown, /Directory/u);
      assert.match(shown, /Needs attention.*Confirm import/iu);
      assert.doesNotMatch(shown, /Inspect/u);
      click("inspect-request" + view.directory(true).rows.find((r) => r.session === "ask").id);
      assert.equal(view.inboxSelection(view.inbox()).session, "ask");
      view.handleKeyDown({ key: "5" }, cx);
      assert.match(text(), /Needs attention/iu);
      assert.match(shown, /4 waiting.*cargo test.*node --test.*low memory.*1m 19s/iu);
      assert.match(shown, /Last check failed/u);
      assert.doesNotMatch(shown, /Avg wait|Gate history|Pause for reboot/iu);
      click("gate-history");
      assert.match(text(), /Last check failed.*Wait 8s · Run 1s/u);
      assert.match(text(), /Avg wait 3s · Avg run 30s/u);
      assert.match(shown, /Shared worktrees.*repo · main.*2 active/iu);
      assert.doesNotMatch(shown, /Fix storage|Check indexing|\.git/u);
      click("worktree-/repo");
      assert.match(text(), /Fix storage.*Check indexing/u);
      assert.doesNotMatch(shown, /build 4|Isolated work|Inactive work|In progress|Recent completions/u);
      click("gate-more");
      assert.match(text(), /build 4/u);
      const row = view.directory(true).rows.find((r) => r.session === "two");
      view.agentSearch.set_value("mismatch");
      view.statusFilter = "blocked";
      click("inspect-tree" + row.id);
      assert.equal(view.inboxSelection(view.inbox()).session, "two");
      assert.doesNotMatch(text(), /Fix storage|Recent completions|In progress|Choose a recipient/u);
      view.inboxInput.set_value("Draft kept");
      view.handleKeyDown({ key: "5" }, cx);
      assert.match(text(), /Shared worktrees/iu);
      click("inspect-tree" + row.id);
      assert.equal(view.inboxInput.value(), "Draft kept");
      click("desk-inbox");
      view.handleKeyDown({ key: "1" }, cx);
      assert.match(text(), /Choose a recipient.*Check indexing/u);
      view.agentSearch.set_value("indexing");
      assert.doesNotMatch(text(), /Fix storage/u);
      click("recipient-" + row.id);
      assert.equal(view.inboxSelection(view.inbox()).session, "two");
      assert.equal(view.inboxInput.value(), "Draft kept");
      assert.ok(view.composing);
      click("desk-inbox");
      view.handleKeyDown({ key: "2" }, cx);
      assert.ok(view.showMission);
      click("cancel-start");
      assert.ok(view.coordination);
      view.statusFailed = true;
      assert.match(text(), /Status unavailable/u);
      assert.doesNotMatch(text(), /cargo test|Fix storage/u);
      view.statusFailed = false;
      view.statusData = { sessions: [], gate: { is_taken: false } };
      view.peers = [];
      assert.match(text(), /No pending requests.*Free/iu);
      assert.doesNotMatch(text(), /Shared worktrees|Pause for reboot|Directory/iu);
      click("machine-options");
      assert.match(text(), /Pause for reboot/u);
      assert.deepEqual(getHerdrCalls().hc, []);
      view.close();
    }
  });

  it("shows pending checkpoints, draining jobs, resume and temporary priority on both desks", async () => {
    for (const Mod of [OrkMod, OrkAmpMod]) {
      const changes = [];
      const gate = { is_taken: false };
      resetHerdrStubs({
        isChecking: true,
        exec: async (_bin, args) => {
          if (args[0] === "gate") {
            if (args[1] === "--handoff") {
              return { code: 0, stdout: JSON.stringify({
                since_ms: gate.handoff_ms, sessions: [{ name: "oak", focus: "Parse files", next: "Review pending changes" }],
              }) };
            }
            changes.push(args[1]);
            gate.handoff_ms = 1234;
            gate.quiet = args[1] === "--pause" ? { mode: "paused", pending: ["oak"] } : null;
          }
          return { code: 0, stdout: JSON.stringify({ sessions: [], runs: [], gate }) };
        },
      });
      const cx = createMockCx();
      const view = new Mod();
      view.init({ bare: true }, cx);
      setChecking(false);
      await view.refreshAll(cx);
      const text = () => collectElementTexts(view.render(cx)).join(" | ");
      assert.doesNotMatch(text(), /Pause for reboot/u);
      view.changePause(true, cx);
      view.changePause(true, cx);
      await Promise.all(cx.spawned);
      assert.match(text(), /wrapping up.*missing notes.*Resume.*oak/u);
      assert.doesNotMatch(text(), /tracked work quiet|Pause for reboot|Free/u);
      view.statusData.gate.quiet.pending = [];
      view.statusData.gate.is_taken = true;
      assert.match(text(), /gate occupied/u);
      view.statusData.gate.is_taken = false;
      assert.match(text(), /tracked work quiet/u);
      view.changePause(false, cx);
      await Promise.all(cx.spawned);
      assert.deepEqual(changes, ["--pause", "--resume"]);
      assert.doesNotMatch(text(), /Pause for reboot|Review pending changes/u);
      view.machineOpen = true;
      view.toggleHandoff(cx);
      await Promise.all(cx.spawned);
      assert.match(text(), /Parse files.*Review pending changes/u);
      view.toggleHandoff(cx);
      assert.doesNotMatch(text(), /Review pending changes/u);
      view.statusData.gate.quiet = { mode: "urgent" };
      view.statusData.gate.is_taken = true;
      view.statusData.gate.sampling = true;
      assert.match(text(), /Urgent benchmark/u);
      assert.match(text(), /Checking load/u);
      assert.doesNotMatch(text(), /Pause for reboot|wrapping up|Running/u);
      view.close();
    }
  });
});

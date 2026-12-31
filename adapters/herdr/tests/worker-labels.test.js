// What both skins show of a worker that says on its labels how it stands.
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { collectAttrValues, findElementById, findNodeWithChildText } from "./helpers/element-tree.js";
import { collectElementTexts, createMockCx, getHerdrCalls, resetHerdrStubs, setChecking } from "./helpers/herdr-stubs.js";
import { withInstalledMods } from "./helpers/installed-mods.js";

const agent = { key: "codex", name: "Codex", agent: true };
const texts = (el) => collectElementTexts(el).join(" | ");
const ink = (el, text) => findNodeWithChildText(el, text)?.attrs.text_color;
const hints = (el) => ["tooltip", "accessibility_label"].flatMap((name) => collectAttrValues(el, name)).join(" | ");

/** Four workers of the session in t1: at work, in line at the gate, stuck, and one of an older version. */
function world(props = {}) {
  const stands = [["working", "Parser done"], ["waiting", "Site build runs first"], ["blocked", "No key for the registry"], []];
  const workers = stands.map(([state, update], i) => ({
    address: "w" + (i + 1), parent: "t1", state: "live", cwd: "/work/app", created_ms: Date.now(), program: { key: "ork", name: "ork" },
    labels: { "ork.run": String(i + 1), "ork.harness": "codex", "ork.focus": "Task " + (i + 1),
      ...(state && { "ork.state": state, "ork.update": update }) },
  }));
  const host = { address: "t1", state: "live", cwd: "/work/app", program: agent, status: "working", labels: { "ork.name": "ares-app-1f" } };
  const runs = workers.map((_, i) => ({ id: i + 1, kind: "run", harness: "codex", model: "m-1", directory: "/work/app", started: 1 }));
  resetHerdrStubs({
    props, terminals: [host, ...workers],
    panes: [{ pane: "p1", tab: "a", ...host, terminal: "t1", focused: true }],
    agents: [{ ...host, pane: "p1", space: "s", space_name: "app", tab_name: "1", since: 1, seq: 0 }],
    spaces: [{ id: "s", name: "app", folder: "/work/app", active: true, tabs: [{ id: "a", index: 1, name: "1", active: true }] }],
    exec: async (_bin, args) => ({ code: 0, stdout: JSON.stringify(args[0] === "status" ? { sessions: [], runs } : { accounts: [] }) }),
  });
  return workers;
}

describe("workers with labels", () => {
  let load;
  withInstalledMods(({ loadMod }) => { load = loadMod; });
  const mount = async (mod, props = {}) => {
    const view = new (await load(mod))();
    view.init?.(props, createMockCx());
    return view;
  };

  for (const mod of ["ork", "ork-amp"]) {
    it(mod + " lists what each worker says and marks the ones that wait or need someone", async () => {
      const workers = world();
      const cx = createMockCx();
      const panel = await mount(mod, { bare: true, allSpaces: true });
      panel.deckHeight = 900;
      setChecking(false);
      await panel.refreshAll(cx);
      const card = (id) => findElementById(panel.render(cx), "inbox-" + panel.inbox().rows.find((row) => row.runId === id).id);
      const [working, waiting, blocked, old] = [1, 2, 3, 4].map(card);
      assert.match(texts(working), /Task 1 \| Parser done/);
      assert.doesNotMatch(texts(working), /waiting|needs you/i);
      assert.match(texts(waiting), /waiting.*Task 2 \| Site build runs first/i);
      assert.ok(collectAttrValues(waiting, "text_color").includes("#5aa9ff"));
      assert.match(texts(blocked), /needs you.*Task 3 \| No key for the registry/i);
      assert.equal(ink(blocked, "No key for the registry"), "#ff6b6b");
      assert.doesNotMatch(texts(blocked), /Reason unavailable/);
      assert.match(texts(old), /Task 4/);
      assert.doesNotMatch(texts(old), /waiting|needs you/i);
      assert.deepEqual(getHerdrCalls().badge.flat(), ["1"]);

      panel.navigate("inbox");
      const { id } = panel.directory(true).rows.find((row) => row.runId === 3);
      const request = findElementById(panel.render(cx), "inspect-request" + id);
      assert.match(texts(request), /Needs attention.*\| Task 3 \| No key for the registry \| .*Codex/i);
      assert.match(hints(request), /Task 3\nNo key for the registry/);

      workers[0].labels = { ...workers[0].labels, "ork.state": "blocked", "ork.update": "Which port?" };
      await panel.refreshAll(cx);
      assert.deepEqual(getHerdrCalls().notify.map((note) => note.body), ["Which port?"]);
      panel.close();
    });
  }

  for (const [mod, marks] of [["ork-pane", ["Working", "Waiting", "Needs you"]], ["ork-amp-pane", ["WORKING", "WAITING", "NEEDS YOU"]]]) {
    it(mod + " names the state of a worker in its own terminal", async () => {
      for (const [i, mark] of marks.entries()) {
        const worker = world({ pane: "p2" })[i];
        const { panes } = await import("herdr");
        panes().push({ pane: "p2", tab: "a", terminal: worker.address, program: worker.program, cwd: worker.cwd });
        const view = await mount(mod, { pane: "p2" });
        view.barWidth = 900;
        assert.ok(collectElementTexts(view.render(createMockCx())).includes(mark), mark);
        view.close();
      }
    });
  }

  it("the Amp sidebar, strip, deck and Go to agree with the panel", async () => {
    const cx = createMockCx();
    world({ pane: "p1" });
    const strip = await mount("ork-amp-pane", { pane: "p1" });
    strip.barWidth = 900;
    strip.barHeight = 200;
    const jobs = texts(strip.render(cx));
    assert.match(jobs, /HELP \| Task 3 \| No key for the registry \| RUN \| Task 1 \| Parser done/);
    assert.match(jobs, /WAIT \| Task 2 \| Site build runs first \| LIVE \| Task 4/);
    const third = world({ part: "agents" })[2];
    const side = await mount("ork-amp-side", { part: "agents" });
    const [working, waiting, blocked, old] = [1, 2, 3, 4].map((id) => findElementById(side.render(cx), "helper-t1-w" + id));
    assert.match(texts(working), /Task 1 \| <1M \| Parser done/);
    assert.match(hints(working), /Task 1 · Parser done/);
    assert.match(texts(waiting), /Task 2 \| <1M \| Site build runs first/);
    assert.match(hints(waiting), /Waiting at the gate/);
    assert.match(texts(blocked), /Task 3 \| <1M \| ! \| No key for the registry/);
    assert.match(hints(blocked), /Needs you/i);
    assert.deepEqual([ink(working, "Parser done"), ink(blocked, "No key for the registry")], ["#6e778a", "#ff6b6b"]);
    assert.match(texts(old), /Task 4 \| <1M$/);
    assert.deepEqual([working, waiting, blocked, old].map((row) => row.attrs.h), [40, 40, 40, 26]);
    for (const row of [working, waiting, blocked, old]) {
      assert.equal(row.childrenList.at(-1).childrenList[0].attrs.gap, 7);
      const through = row.childrenList.at(-2).childrenList.some(({ attrs }) => attrs.top === 0 && attrs.bottom === 0);
      assert.equal(through, row !== old, "the line runs through to the next worker, and ends at the last");
    }
    assert.doesNotMatch(hints(old), /waiting|needs you/i);
    const { agents, panes, setShared } = await import("herdr");
    third.labels["herdr.pinned"] = "1";
    panes().push({ ...third, pane: "p3", tab: "a", terminal: "w3" });
    agents().push({ ...third, pane: "p3", status: "working", space_name: "app", tab_name: "1", since: 1, seq: 1, pinned: true });
    const own = findElementById(side.render(cx), "agent-w3");
    assert.match(texts(own), /Task 3 \| No key for the registry$/);
    assert.equal(ink(own, "No key for the registry"), "#ff6b6b");
    panes().pop();
    agents().pop();
    setShared("agents.sort", "grouped");
    assert.match(texts(side.render(cx)), /1 NEEDS YOU/);
    const deck = await mount("ork-amp-deck");
    assert.match(hints(deck.render(cx)), /1 blocked/);
    const go = await mount("ork-picker");
    go.input.set_value("site build");
    assert.match(texts(go.render(cx)), /Task 2.*Waiting/);
    for (const view of [side, strip, deck, go]) view.close?.();
  });
});

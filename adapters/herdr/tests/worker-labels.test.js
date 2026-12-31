// What both skins show of a worker that says on its labels how it stands.
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { collectAttrValues, findElementById } from "./helpers/element-tree.js";
import { collectElementTexts, createMockCx, getHerdrCalls, resetHerdrStubs, setChecking } from "./helpers/herdr-stubs.js";
import { withInstalledMods } from "./helpers/installed-mods.js";

const agent = { key: "codex", name: "Codex", agent: true };
const texts = (el) => collectElementTexts(el).join(" | ");
const hints = (el) => ["tooltip", "accessibility_label"].flatMap((name) => collectAttrValues(el, name)).join(" | ");

/** Four workers of the session in t1: at work, in line at the gate, stuck, and one of an older version. */
function world(props = {}) {
  const stands = [["working", "Parser done"], ["waiting", "Site build runs first"], ["blocked", "No key for the registry"], []];
  const workers = stands.map(([state, update], i) => ({
    address: "w" + (i + 1), parent: "t1", state: "live", cwd: "/work/app", program: { key: "ork", name: "ork" },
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
      assert.match(texts(working), /Parser done/);
      assert.doesNotMatch(texts(working), /Task 1|waiting|needs you/i);
      assert.match(hints(working), /Task 1/);
      assert.match(texts(waiting), /waiting.*Site build runs first/i);
      assert.ok(collectAttrValues(waiting, "text_color").includes("#5aa9ff"));
      assert.match(texts(blocked), /needs you.*No key for the registry/i);
      assert.doesNotMatch(texts(blocked), /Reason unavailable/);
      assert.match(texts(old), /Task 4/);
      assert.doesNotMatch(texts(old), /waiting|needs you/i);
      assert.deepEqual(getHerdrCalls().badge.flat(), ["1"]);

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
    assert.match(texts(strip.render(cx)), /HELP.*No key for the registry.*RUN.*Parser done.*WAIT.*Site build runs first.*Task 4/);
    world({ part: "agents" });
    const side = await mount("ork-amp-side", { part: "agents" });
    const [working, waiting, blocked, old] = [1, 2, 3, 4].map((id) => findElementById(side.render(cx), "helper-t1-w" + id));
    assert.match(texts(working), /Parser done/);
    assert.match(hints(working), /Parser done · Task 1/);
    assert.match(texts(waiting), /Site build runs first/);
    assert.match(hints(waiting), /Waiting at the gate/);
    assert.match(texts(blocked), /No key for the registry/);
    assert.match(hints(blocked), /Needs you/i);
    assert.match(texts(old), /Task 4/);
    assert.doesNotMatch(hints(old), /waiting|needs you/i);
    const { setShared } = await import("herdr");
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

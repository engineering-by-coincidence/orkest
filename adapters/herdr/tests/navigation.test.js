import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { after, test } from "node:test";
import { collectElementTexts, createMockCx, getHerdrCalls, resetHerdrStubs } from "./helpers/herdr-stubs.js";

const dir = mkdtempSync(join(tmpdir(), "ork-nav-"));
after(() => rmSync(dir, { recursive: true, force: true }));
execFileSync("sh", [fileURLToPath(new URL("../install.sh", import.meta.url)), "--ork", "/bin/echo"], {
  env: { ...process.env, HERDR_APP_HOME: dir },
});
const cx = createMockCx();
async function mount(mod, props = {}) {
  const view = new (await import(join(dir, "mods", mod, "main.js"))).default();
  view.init(props, cx);
  return view;
}
const text = (view) => collectElementTexts(view.render(cx)).join(" | ");
function find(el, id) {
  if (el.elementId === id) return el;
  for (const child of el.childrenList || []) {
    const hit = find(child, id);
    if (hit) return hit;
  }
}

const program = { name: "Claude Code", key: "claude", agent: true };
const tabs = ["a", "b", "c"].map((id, i) => ({ id, index: i + 1, name: String(i + 1), active: !i }));
const panes = tabs.map(({ id }) => ({ tab: id, terminal: "box/" + id, pane: "p" + id, program, title: "✳ Claude Code" }));
const spaces = [{ id: "remote", name: "tardigr8", active: true, machine: "box", tabs }];
const terminals = [
  { address: "a", state: "live", labels: { "ork.focus": "Wrong host" } },
  { address: "box/a", state: "live", labels: { "ork.name": "snun-demo-6f", "ork.focus": "Power menu" } },
  { address: "box/b", state: "live", labels: { "ork.name": "mars-demo-aa" } },
  { address: "box/c", state: "live", labels: { "ork.focus": "Other task" } },
];
const world = { spaces, panes, terminals };

for (const style of ["ork", "ork-amp"]) {
  test(style + " tabs and overflow distinguish generic agents and keep custom titles", async () => {
    const namedTabs = [...tabs.slice(0, 2), { ...tabs[2], name: "My title", named: true }];
    for (const props of [{}, { hidden: tabs.map((t) => t.id) }]) {
      resetHerdrStubs({ ...world, props, spaces: [{ ...spaces[0], tabs: namedTabs }] });
      const strip = await mount(style + "-tabs", props);
      assert.equal(strip.render(cx).attrs.font_family, "Menlo");
      if (!props.hidden) {
        const add = find(strip.render(cx), "tab-new");
        assert.match(add.attrs.accessibility_label, /start an agent/i);
        add.handlers.on_click({}, cx);
        assert.equal(getHerdrCalls().overlays.at(-1).mod, "new-menu");
      }
      const labels = text(strip);
      assert.match(labels, /Power menu.*tardigr8.*box/);
      assert.match(labels, /mars.*tardigr8.*box/i);
      assert.match(labels, /My title/);
      assert.doesNotMatch(labels, /Wrong host/);
      strip.close();
    }
  });

  test(style + " labels coordination scope, reveals split actions and uses only one quota monitor", async () => {
    const props = { pane: "split" };
    const dock = { id: "usage-dock", content: { mod: "ork-amp", props: { role: "usage-dock" } } };
    resetHerdrStubs({ props, panes: [{ pane: "split", mod: "ork", title: "Orkest" }], layout: { children: [dock] } });
    const header = await mount("ork-pane-title", props);
    const close = find(header.render(cx), "ph-x-split");
    assert.equal(close.attrs.opacity, 0);
    header.render(cx).handlers.on_hover(true, cx);
    find(header.render(cx), "ph-x-split").handlers.on_click({}, cx);
    assert.deepEqual(getHerdrCalls().run.at(-1), { name: "pane.close", args: { pane: "split" } });
    const desk = await mount(style, { bare: true });
    desk.statusData = { sessions: [], gate: { is_taken: false } };
    assert.match(text(desk), /all spaces/i);
    assert.match(text(desk), /this computer/i);
    desk.statusData.gate = { is_taken: true, holder: { command: "build" }, peers: [{ command: "check tests", harness: "codex" }] };
    assert.match(text(desk), /check tests/i);
    const split = await mount(style);
    assert.equal(split.render(cx).attrs.font_family, "Menlo");
    assert.equal(find(split.render(cx), "usage-drawer"), undefined);
    split.focusHandle.focus();
    split.handleKeyDown({ key: "4" }, cx);
    assert.equal(getHerdrCalls().run.at(-1).name, "ork-amp.usage");
    dock.hidden = true;
    assert.ok(find(split.render(cx), "usage-drawer"));
    for (const view of [header, desk, split]) view.close();
  });
}

test("Go to finds tasks, visible names and the right split, with no creation on a miss", async () => {
  const props = { overlay: "go" };
  const split = { ...panes[1], tab: "a", name: "Lunar" };
  const shell = { ...panes[2], program: { shell: true, name: "zsh" }, title: "~" };
  resetHerdrStubs({ ...world, props, panes: [split, panes[0], shell], spaces: [{ ...spaces[0], tabs: [tabs[0], tabs[2]] }] });
  const go = await mount("ork-picker", props);
  function query(value) {
    go.input.set_value(value);
    go.input._listeners.get("change")[0]({}, cx);
    return text(go);
  }
  assert.match(query("tardigr8"), /Power menu/);
  assert.match(query("LUNAR"), /Lunar/);
  for (const value of ["Other task", "Wrong host", "unmatched"]) {
    assert.match(query(value), /No matches/);
    assert.doesNotMatch(text(go), /New tab/i);
    go.render(cx).handlers.on_key_down({ key: "down" }, cx);
    go.input._listeners.get("submit")[0]({}, cx);
  }
  assert.deepEqual(getHerdrCalls().run, []);
  assert.deepEqual(getHerdrCalls().closedOverlays, []);
  assert.match(query(""), /New tab/i);
  for (const value of ["Power", "SNUN", "snun-demo-6f"]) assert.match(query(value), /Power menu/);
  go.input._listeners.get("submit")[0]({}, cx);
  assert.deepEqual(getHerdrCalls().run, [{ name: "pane.focus", args: { pane: "pa" } }]);
  assert.deepEqual(getHerdrCalls().closedOverlays, ["go"]);
});

test("Agents shows live labeled sessions before a native report and offers the same cross-space search", async () => {
  const props = { part: "agents" };
  resetHerdrStubs({ ...world, props });
  const sidebar = await mount("ork-amp-side", props);
  assert.match(text(sidebar), /SNUN.*Power menu/);
  find(sidebar.render(cx), "find-agent").handlers.on_click();
  assert.deepEqual(getHerdrCalls().run.at(-1), { name: "mod.open", args: { name: "ork-picker" } });
});

test("Go to can preview a helper without a pane and never closes the other half of a split", async () => {
  const helper = { address: "box/helper", parent: "box/a", name: "probe", state: "live",
    labels: { "ork.run": "7", "ork.focus": "Measure startup" } };
  resetHerdrStubs({ ...world, panes: [panes[0], { ...panes[1], tab: "a" }], terminals: [...terminals, helper] });
  const go = await mount("ork-picker");
  go.input.set_value("power");
  go.render(cx).handlers.on_key_down({ key: "d", modifiers: { control: true } }, cx);
  assert.deepEqual(getHerdrCalls().run, []);
  go.input.set_value("probe");
  assert.match(text(go), /Measure startup/);
  go.input._listeners.get("submit")[0]({}, cx);
  assert.deepEqual(getHerdrCalls().run, [{ name: "terminal.peek", args: { terminal: "box/helper" } }]);
});

test("background tasks show intent, keep the original alias searchable and preview the right host", async () => {
  const props = { part: "agents" };
  const jobs = [
    { name: "oldcopy", argv: ["nice", "-n", "10", "bash", "/private/cachecopy.sh"] },
    { name: "trial", argv: ["bash", "./drill-after.sh"] },
    { name: "verify", argv: ["ionice", "-c3", "nice", "-n", "2", "bash", "./check-cache.sh"] },
    { name: "integration", argv: ["bash", "./integrated-check.sh"] },
    { name: "rebuild", argv: ["demo-recovery", "run"] },
    { name: "watchci", argv: ["/bin/gh", "run", "watch", "1234"] },
    { name: "check-web", argv: ["sh", "-c", "echo private"], title: "echo private" },
    { name: "backup", labels: { "ork.focus": "Save the report" }, argv: ["cargo", "test"] },
  ].map((k) => ({ ...k, address: "box/" + k.name, state: "live", parent: "box/a", created_ms: Date.now() - 365000 }));
  resetHerdrStubs({ ...world, props, terminals: [...terminals, ...jobs] });
  const sidebar = await mount("ork-amp-side", props);
  const content = text(sidebar);
  assert.match(content, /BACKGROUND TASKS.*8/);
  for (const title of ["Copy cache", "Run drill", "Check cache", "Run integration checks", "Run recovery",
    "Watch GitHub Actions", "Check web", "Save the report"]) assert.ok(content.includes(title), title);
  assert.doesNotMatch(content, /oldcopy|private|cargo|\.sh/);
  const row = find(sidebar.render(cx), "helper-box/a-box/oldcopy");
  assert.match(row.attrs.tooltip, /Copy cache.*oldcopy/);
  assert.match(row.attrs.accessibility_label, /Copy cache.*6m/i);
  assert.ok(row.attrs.tab_stop);
  row.handlers.on_click({}, cx);
  assert.deepEqual(getHerdrCalls().run.at(-1), { name: "terminal.peek", args: { terminal: "box/oldcopy" } });
  find(sidebar.render(cx), "helper-fold-box/a").handlers.on_click({}, cx);
  assert.doesNotMatch(text(sidebar), /Copy cache/);
  jobs[0].status = "blocked";
  assert.match(text(sidebar), /Copy cache/);
  assert.ok(!find(sidebar.render(cx), "helper-fold-box/a").handlers.on_click);
  jobs[0].status = null;
  assert.doesNotMatch(text(sidebar), /Copy cache/);
  const go = await mount("ork-picker");
  for (const q of ["oldcopy", "copy cache"]) {
    go.input.set_value(q);
    assert.match(text(go), /Copy cache/);
  }
  go.input.set_value("private");
  assert.match(text(go), /No matches/);
});

test("background task names stay safe with wrappers, missing arguments and hidden commands", async () => {
  const { describeHelper } = await import(join(dir, "mods/ork-picker/shared/navigation.js"));
  const describe = (argv, extras = {}) => describeHelper({
    address: "t42", name: "verify_files", title: "private", argv, ...extras,
  });
  for (const args of [undefined, null, [], [null], ["bash", "-c", "run private.sh"], ["env", "SECRET=private"]]) {
    const entry = describe(args);
    assert.equal(entry.agent.task, "Verify files");
    assert.doesNotMatch(JSON.stringify(entry), /private/);
  }
  const cmd = ["ork", "gate", "--exclusive", "--", "cargo", "test", "--", "private"];
  assert.equal(describe(cmd).agent.task, "Run Rust tests");
  assert.equal(describe(cmd, { labels: { "ork.focus": "  Review\n exports " } }).agent.task, "Review exports");
  assert.equal(describe(cmd, { program, title: "Review changes" }).agent.task, "Review changes");
  assert.equal(describe(cmd, { labels: { "ork.state": "asking" } }).status, "blocked");
  const labels = { "ork.session": "restored", "ork.focus": "Review changes" };
  const shell = describe(cmd, { program: { shell: true }, labels, title: "echo private" });
  assert.equal(shell.agent.task, "Review changes");
  assert.doesNotMatch(JSON.stringify(shell), /private/);
});

test("generic terminal names fall back to distinct tab numbers, live titles beat the fallback", async () => {
  const list = panes.map(({ terminal }) => ({ address: terminal, state: "live", name: "Claude Code" }));
  resetHerdrStubs({ ...world, terminals: list, panes: [panes[0], panes[1], { ...panes[2], title: "✳ Check mail" }] });
  for (const mod of ["ork-tabs", "ork-amp-tabs", "ork-picker"]) {
    assert.match(text(await mount(mod)), /Claude Code 1.*Claude Code 2.*Check mail/);
  }
});

test("launch commands never become agent captions, even while waiting for a task", async () => {
  const command = 'CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1 claude --settings "{}" --permission-mode';
  const props = { pane: "pa" };
  const list = panes.map((p) => ({ ...p, title: command }));
  const terms = terminals.map((t) => ({ ...t, name: command, title: "claude --resume abc" }));
  terms[1].labels = { "ork.name": "juniper-demo-aa" };
  terms[2].title = "Review changes";
  resetHerdrStubs({ ...world, props, panes: list, terminals: terms });
  for (const mod of ["ork-tabs", "ork-amp-tabs", "ork-picker", "ork-pane-title"]) {
    const view = await mount(mod, props);
    const content = text(view);
    assert.doesNotMatch(content, /EXPERIMENTAL|--settings|--resume/);
    if (mod !== "ork-pane-title") assert.match(content, /juniper.*Review changes.*Other task/i);
    view.close();
  }
  resetHerdrStubs({ ...world, props });
  const header = await mount("ork-pane-title", props);
  assert.match(text(header), /snun/i);
  assert.doesNotMatch(text(header), /Power menu/);
  const named = [{ ...tabs[0], name: "My project", named: true }];
  resetHerdrStubs({ ...world, props, spaces: [{ ...spaces[0], tabs: named }] });
  assert.match(text(header), /snun.*Power menu/i);
  header.close();
});

test("only a local terminal can use the task and name from a matching local session", async () => {
  const shared = { "ork.telemetry": { agentsBySession: { one: { fullName: "vista-demo", task: "Set colours" } } } };
  const local = { ...panes[0], terminal: "a", pane: "home" };
  const pair = [local, panes[1]].map((p) => ({ address: p.terminal, state: "live", labels: { "ork.session": "one" } }));
  const here = { id: "local", name: "home", tabs: [tabs[0]] };
  resetHerdrStubs({ shared, panes: [local, panes[1]], terminals: pair, spaces: [here, { ...spaces[0], tabs: [tabs[1]] }] });
  const go = await mount("ork-picker");
  for (const query of ["vista", "colours"]) {
    go.input.set_value(query);
    assert.match(text(go), /Set colours.*home.*Local/);
    assert.doesNotMatch(text(go), /tardigr8/);
  }
  go.input._listeners.get("submit")[0]({}, cx);
  assert.deepEqual(getHerdrCalls().run, [{ name: "pane.focus", args: { pane: "home" } }]);
  go.close();
});

for (const style of ["ork", "ork-amp"]) {
  test(style + " anchors a full-width title and contextual controls to each pane", async () => {
    const layout = JSON.parse(readFileSync(join(dir, "layouts", style + ".json"), "utf8"));
    const main = (n) => n.id === "center" ? n.children : n.children?.map(main).find(Boolean);
    const [body, lower] = main(layout);
    const bar = body.content.pane.header;
    assert.equal(bar.height, 28);
    assert.equal(lower.content.mod, style + "-pane");
    assert.equal(bar.position, "top");
    assert.equal(bar.content.mod, "ork-pane-title");
    const pair = [panes[0], { ...panes[1], tab: "a", focused: true }];
    const group = [{ ...spaces[0], tabs: [{ ...tabs[0], panes: 2 }] }];
    for (const height of style === "ork" ? [60] : [30, 54, 104]) {
      lower.size.px = height;
      const props = { pane: "pa" };
      resetHerdrStubs({ ...world, props, layout, panes: pair, spaces: group });
      const strip = await mount(style + "-tabs");
      assert.match(text(strip), /snun.*mars.*tardigr8/i);
      const view = await mount(bar.content.mod, props);
      const idle = view.render(cx);
      assert.ok(idle.attrs.size_full);
      assert.match(text(view), /Power menu/);
      assert.doesNotMatch(text(view), /mars/i);
      resetHerdrStubs({ ...world, props: { pane: "pb" }, layout, panes: pair, spaces: group });
      const other = await mount(bar.content.mod, { pane: "pb" });
      const otherHeader = other.render(cx);
      assert.match(collectElementTexts(otherHeader).join(), /mars/i);
      resetHerdrStubs({ ...world, layout, props: lower.content.props, panes: pair, spaces: group });
      idle.handlers.on_size_change({ width: 410 });
      otherHeader.handlers.on_size_change({ width: 320 });
      const footer = await mount(lower.content.mod);
      const details = footer.render(cx);
      assert.equal(find(details, "detail-pa").attrs.flex_grow, 410);
      assert.equal(find(details, "detail-pb").attrs.flex_grow, 320);
      assert.ok(find(details, "pane-head-pa"));
      assert.ok(find(details, "pane-head-pb"));
      assert.ok(!find(details, "ph-x-pa"));
      assert.equal(Boolean(find(details, "amp-ticker-shade-pa")), height === 30);
      pair[1].zoomed = true;
      assert.ok(!find(footer.render(cx), "detail-pa"));
      pair[1].zoomed = false;
      footer.close();
      other.close();
      resetHerdrStubs({ ...world, props, layout, panes: pair, spaces: group });
      const actions = find(idle, "ph-actions-pa");
      const close = find(idle, "ph-x-pa");
      assert.equal(close.attrs.opacity, 0);
      close.handlers.on_click({}, cx);
      assert.deepEqual(getHerdrCalls().run, []);
      idle.handlers.on_hover(true, cx);
      const hover = view.render(cx);
      assert.ok(actions.attrs.absolute);
      assert.ok(!find(hover, "ph-actions-pa").attrs.absolute);
      assert.equal(actions.attrs.w, find(hover, "ph-actions-pa").attrs.w);
      assert.equal(collectElementTexts(idle).join(), collectElementTexts(hover).join());
      for (const key of ["r", "d", "z", "x"]) {
        const button = find(hover, "ph-" + key + "-pa");
        assert.equal(button.attrs.opacity, 1);
        assert.ok(button.attrs.tab_stop && button.attrs.accessibility_label && button.attrs.focus);
        button.handlers.on_click({}, cx);
      }
      assert.deepEqual(getHerdrCalls().run, [
        { name: "pane.split", args: { pane: "pa", direction: "right" } },
        { name: "pane.split", args: { pane: "pa", direction: "down" } },
        { name: "pane.zoom", args: { pane: "pa" } }, { name: "pane.close", args: { pane: "pa" } },
      ]);
      hover.handlers.on_hover(false, cx);
      const zoom = find(view.render(cx), "ph-z-pa");
      zoom.attrs.track_focus.focus();
      const active = find(view.render(cx), "ph-z-pa");
      assert.equal(active.attrs.opacity, 1);
      active.handlers.on_click({}, cx);
      assert.equal(getHerdrCalls().run.at(-1).name, "pane.zoom");
      view.close();
      strip.close();
    }
  });
}

for (const style of ["ork", "ork-amp"]) {
  test(style + " keeps adjacent columns aligned when two panes share the right column", async () => {
    const group = [...panes, { ...panes[2], pane: "pd" }].map(p => ({ ...p, tab: "a" }));
    const layout = JSON.parse(readFileSync(join(dir, "layouts", style + ".json"), "utf8"));
    const props = { role: "details" };
    const widths = { pa: 499, pb: 168, pc: 329, pd: 329 };
    resetHerdrStubs({ ...world, props, layout, panes: group, shared: { "ork.paneWidths": widths } });
    const footer = await mount(style + "-pane", props);
    footer.render(cx).handlers.on_size_change({ width: 1004 }, cx);
    const weights = () => footer.render(cx).childrenList.map(child => child.attrs.flex_grow);
    assert.deepEqual(weights(), [501, 170, 165, 165]);
    group.reverse();
    assert.deepEqual(weights(), [165, 165, 170, 501]);
    group[0].zoomed = true;
    const { measurePane } = await import(join(dir, "mods", style + "-pane/shared/pane-details.js"));
    measurePane("pd", 1002);
    group[0].zoomed = false;
    assert.deepEqual(weights(), [165, 165, 170, 501]);
    group.splice(1, 1);
    assert.deepEqual(weights(), [331, 170, 501]);
    footer.close();
  });
}

test("identical header widths use painted positions to locate the stacked pair", async () => {
  const group = panes.map(p => ({ ...p, tab: "a" }));
  const props = { role: "details" };
  const layout = JSON.parse(readFileSync(join(dir, "layouts/ork-amp.json"), "utf8"));
  const shared = { "ork.paneWidths": { pa: 600, pb: 600, pc: 600 } };
  resetHerdrStubs({ ...world, props, layout, panes: group, shared, settings: { zoom: 1.5 }, layoutOptions: { pane_gaps: "8" } });
  const footer = await mount("ork-amp-pane", props);
  footer.render(cx).handlers.on_size_change({ width: 1218 }, cx);
  const { locatePane } = await import(join(dir, "mods/ork-pane-title/shared/pane-details.js"));
  const weights = () => footer.render(cx).childrenList.map(child => child.attrs.flex_grow);
  locatePane("pa", 150);
  locatePane("pb", 765);
  locatePane("pc", 765);
  assert.deepEqual(weights(), [402, 197, 197]);
  locatePane("pb", 150);
  assert.deepEqual(weights(), [197, 197, 402]);
  footer.render(cx).handlers.on_size_change({ width: 1833 }, cx);
  assert.deepEqual(weights(), [402, 402, 402]);
  footer.close();
});

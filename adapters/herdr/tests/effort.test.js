// Both skins render the same effort from live labels, model suffixes and sidebar rows.
import assert from "node:assert/strict";
import { test } from "node:test";
import { buildLaunchArgv, LAUNCH_HARNESSES, parseAgentIdentity } from "../shared/identity.js";
import { agentDetails } from "../shared/model.js";

const levels = ["none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra", "persistent"];

test("effort badges keep the reported name through every source", () => {
  for (const [level, label] of levels.entries()) {
    const raw = parseAgentIdentity("agent", "model", label.toUpperCase());
    assert.equal(raw.effortLabel, label);
    assert.equal(raw.effortLevel, level);
    for (const model of [`model-${label}`, `model (${label})`, `model [${label}]`]) {
      assert.deepEqual(parseAgentIdentity("agent", model), raw);
    }
    assert.equal(parseAgentIdentity(`agent-model-${label}-ac`).effortLabel, label);
    assert.deepEqual(agentDetails(raw), [level ? `${label} effort` : "No effort"]);
  }
  assert.equal(parseAgentIdentity("agent", "model-max", "ultra").effortLabel, "ultra");
  assert.equal(parseAgentIdentity("agent", "model", "future").effortLabel, "future");
  assert.equal(parseAgentIdentity("agent", "model").effortLabel, "");
});

test("every effort in the launcher has a badge and survives argument construction", () => {
  for (const { id, efforts } of LAUNCH_HARNESSES) {
    if (id === "codex") assert.ok(efforts.includes("persistent"));
    if (id === "claude-code" || id === "kiro") {
      assert.deepEqual(efforts, ["low", "medium", "high", "xhigh", "max"]);
    }
    for (const effort of efforts) {
      assert.ok(levels.includes(effort));
      const args = buildLaunchArgv(id, { effort });
      assert.ok(args.includes(id === "codex" ? `model_reasoning_effort="${effort}"` : effort));
    }
  }
});

test("both installed skins distinguish every full and compact badge", async (t) => {
  const { execFileSync } = await import("node:child_process");
  const { mkdtempSync, rmSync, writeFileSync } = await import("node:fs");
  const { tmpdir } = await import("node:os");
  const { join } = await import("node:path");
  const { fileURLToPath, pathToFileURL } = await import("node:url");
  const { collectElementTexts } = await import("./helpers/herdr-stubs.js");
  const home = mkdtempSync(join(tmpdir(), "ork-effort-"));
  t.after(() => rmSync(home, { recursive: true, force: true }));
  const fake = join(home, "ork");
  writeFileSync(fake, "#!/bin/sh\nexit 0\n", { mode: 0o755 });
  execFileSync("sh", [fileURLToPath(new URL("../install.sh", import.meta.url)), "--ork", fake], {
    env: { ...process.env, HERDR_APP_HOME: home },
  });
  const load = (file) => import(pathToFileURL(join(home, "mods", file)).href);
  const classic = await load("ork-pane/pane-header.js");
  const amp = await load("ork-amp-pane/pane-widgets.js");
  const { ampPalette } = await load("ork-amp-pane/shared/amp-palette.js");
  const theme = { muted: "#aabbcc", background: "#111318" };
  const skins = [
    (n, label, compact) => classic.renderEffortBadge(n, label, theme.background, theme, compact),
    (n, label, compact) => amp.renderEffortBadge(n, label, ampPalette(theme), "Custom Mono", theme, compact),
  ];
  for (const render of skins) {
    const shapes = new Set();
    for (const [level, label] of levels.entries()) {
      const full = render(level, label, false);
      assert.equal(collectElementTexts(full).join("").toLowerCase(), label);
      const small = render(level, label, true);
      assert.equal(small.attrs.tooltip, `Effort: ${label}`);
      assert.equal(small.attrs.accessibility_label, small.attrs.tooltip);
      assert.deepEqual(collectElementTexts(small), []);
      const [icon] = small.childrenList;
      const bars = icon.childrenList.filter((bar) => bar.attrs.bg?.length === 7);
      shapes.add(bars.length ? bars.length : icon.childrenList.length ? "loop" : "ring");
    }
    assert.equal(shapes.size, levels.length);
  }
});

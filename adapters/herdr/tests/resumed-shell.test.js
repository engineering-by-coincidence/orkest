import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "node:test";
import { collectElementTexts, createMockCx, getHerdrCalls, resetHerdrStubs } from "./helpers/herdr-stubs.js";

const { refreshBackground, resumeInPane, resumeTarget } = await import("../shared/resume.js");
const { confirmedPanes } = await import("../shared/restored.js");
const { visibleAgents } = await import("../shared/navigation.js");
const session = "12345678-1234-4abc-bdef-012345678901";
const labels = { "ork.session": session, "ork.harness": "codex", "ork.name": "mars-demo" };
const pane = { pane: "p1", terminal: "box/t1", cwd: "/repo", program: { name: "bash", shell: true } };
const term = { address: pane.terminal, pid: 7, foreground: { pid: 42 }, labels, state: "live", program: pane.program };

test("both headers recognize a live resume inside Bash and retire it when it exits", async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "ork-shell-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(join(dir, "ps"), '#!/bin/sh\nprintf "%s\\n" "$ROWS"\n', { mode: 0o700 });
  writeFileSync(join(dir, "pgrep"), "#!/bin/sh\necho 5\n", { mode: 0o700 });
  execFileSync("sh", [fileURLToPath(new URL("../install.sh", import.meta.url)), "--ork", join(dir, "ps")], {
    env: { ...process.env, HERDR_APP_HOME: dir },
  });
  for (const mod of ["ork-pane", "ork-amp-pane"]) {
    let rows = "42 codex codex --no-daemon resume " + session;
    const exec = async (cmd, args) => {
      const r = spawnSync(cmd, args, { encoding: "utf8", env: { PATH: dir + ":/usr/bin:/bin", ROWS: rows } });
      return { code: r.status, stdout: r.stdout };
    };
    resetHerdrStubs({ props: { pane: "p1" }, panes: [pane], terminals: [term], isChecking: false, exec });
    const view = new (await import(dir + "/mods/" + mod + "/main.js")).default(), cx = createMockCx();
    view.init({}, cx);
    const header = () => collectElementTexts(view.render(cx)).join(" ");
    assert.doesNotMatch(header(), /Resume mars/);
    await Promise.resolve();
    await Promise.all(cx.spawned.slice(-1));
    assert.match(header(), /mars/i);
    assert.doesNotMatch(header(), /Resume|bash/i);
    assert.equal(confirmedPanes()[0].program.key, "codex");
    assert.equal(visibleAgents()[0].address, "box/t1");
    term.foreground.pid++;
    assert.equal(visibleAgents().length, 0);
    term.foreground.pid--;
    assert.equal(getHerdrCalls().exec[0].opts.on, "box");
    const target = resumeTarget(pane, [term]);
    await resumeInPane(target, cx);
    assert.deepEqual(getHerdrCalls().hc, []);
    rows = "42 codex codex resume other\n43 codex codex resume " + session + "\n42 echo echo resume " + session;
    cx.intervals.find((i) => i.ms >= 5000).fn(cx);
    await Promise.all(cx.spawned.slice(-1));
    assert.match(header(), /Resume mars/);
    assert.equal(confirmedPanes()[0].program.name, "bash");
    assert.equal(visibleAgents().length, 0);
    view.close();
  }
});

test("the Winamp roster discovers a restored shell before its tab is opened", async () => {
  const exec = async () => ({ code: 0, stdout: "1" });
  resetHerdrStubs({ panes: [{ ...pane, tab: "hidden" }], terminals: [term], isChecking: false, exec });
  await refreshBackground();
  assert.equal(visibleAgents()[0].address, term.address);
});

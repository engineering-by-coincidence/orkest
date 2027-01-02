import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "node:test";
import { collectElementTexts, createMockCx, getHerdrCalls, resetHerdrStubs } from "./helpers/herdr-stubs.js";

const { checkShell, refreshBackground, resumeInPane, resumeTarget } = await import("../shared/resume.js");
const { confirmedPanes } = await import("../shared/restored.js");
const { visibleAgents } = await import("../shared/navigation.js");
const session = "12345678-1234-4abc-bdef-012345678901";
const labels = { "ork.session": session, "ork.harness": "codex", "ork.name": "mars-demo" };
const pane = { pane: "p1", terminal: "box/t1", cwd: "/repo", program: { name: "bash", shell: true } };
const term = { address: pane.terminal, pid: 7, foreground: { pid: 42 }, labels, state: "live", program: pane.program };

test("both headers recognize a live resume inside Bash and retire it when it exits", async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "ork-shell-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(join(dir, "ps"), '#!/bin/sh\nprintf "%s\\n" "${ROWS:-bash}"\n', { mode: 0o700 });
  writeFileSync(join(dir, "pgrep"), '#!/bin/sh\n[ -n "$ROWS" ] && echo 5\n', { mode: 0o700 });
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
    assert.doesNotMatch(header(), /Resume mars/);
    await resumeInPane(target, cx);
    assert.deepEqual(getHerdrCalls().hc, []);
    rows = "";
    cx.intervals.find((i) => i.ms >= 5000).fn(cx);
    await Promise.all(cx.spawned.slice(-1));
    assert.match(header(), /Resume mars/);
    assert.equal(confirmedPanes()[0].program.name, "bash");
    assert.equal(visibleAgents().length, 0);
    view.close();
  }
});

test("a local Codex can switch session in the same process, but a remote PID is unrelated", async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "ork-switched-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(join(dir, "pgrep"), '#!/bin/sh\n[ "$2" = 42 ] && [ "$4" = codex ] && echo 5\n', { mode: 0o700 });
  writeFileSync(join(dir, "ps"), '#!/bin/sh\necho "42 codex codex resume previous"\n', { mode: 0o700 });
  const exec = async (cmd, args) => {
    const r = spawnSync(cmd, args, { encoding: "utf8", env: { PATH: dir + ":/usr/bin:/bin" } });
    return { code: r.status, stdout: r.stdout };
  };
  for (const [terminal, process, expected] of [["t1", 5, true], ["t1", 7, false], ["box/t1", 5, false]]) {
    const shared = { "ork.telemetry": { agentsBySession: { [session]: { harness: "codex", process } } } };
    const panes = [{ ...pane, terminal, tab: "hidden" }];
    resetHerdrStubs({ panes, terminals: [{ ...term, address: terminal }], isChecking: false, exec, shared });
    await refreshBackground();
    assert.equal(Boolean(confirmedPanes()[0].resumed), expected);
  }
});

test("the Winamp roster discovers a restored shell before its tab is opened", async () => {
  const exec = async () => ({ code: 0, stdout: "1" });
  resetHerdrStubs({ panes: [{ ...pane, tab: "hidden" }], terminals: [term], isChecking: false, exec });
  await refreshBackground();
  assert.equal(visibleAgents()[0].address, term.address);
  const second = { ...term, address: "box/t9", pid: 15 };
  assert.equal(resumeTarget({ ...pane, terminal: second.address }, [term, second]).existing, term.address);
});

test("a restored Claude child must resume this exact conversation directly under the shell", async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "ork-claude-shell-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(join(dir, "ps"), '#!/bin/sh\nprintf "%s\\n" "${ROWS:-bash}"\n', { mode: 0o700 });
  writeFileSync(join(dir, "pgrep"), '#!/bin/sh\n[ "$4" = claude ] && echo 5\n', { mode: 0o700 });
  const shell = { ...term, labels: { ...labels, "ork.harness": "claude-code" } };
  let rows;
  const exec = async (cmd, args) => {
    const r = spawnSync(cmd, args, { encoding: "utf8", env: { PATH: dir + ":/usr/bin:/bin", ROWS: rows } });
    return { code: r.status, stdout: r.stdout };
  };
  resetHerdrStubs({ panes: [{ ...pane, tab: "hidden" }], terminals: [shell], isChecking: false, exec });
  for (const flags of ["--resume ", "--settings {} --resume "]) {
    rows = "42 claude /bin/claude " + flags + session + " --model opus --effort xhigh";
    await refreshBackground();
    assert.equal(visibleAgents()[0].app, "claude-code");
    await resumeInPane(resumeTarget(pane, [shell]), createMockCx());
    assert.deepEqual(getHerdrCalls().hc, []);
  }
  rows = [
    "41 claude claude --resume " + session,
    "42 claude claude --resume " + session + " --fork-session",
    "42 claude claude --resume other",
    "42 echo echo --resume " + session,
    "42 codex codex resume " + session,
  ].join("\n");
  await refreshBackground();
  assert.deepEqual(visibleAgents(), []);
});

test("stale checks and clicks cannot attach a session to a recycled terminal", async () => {
  const shell = { ...term, created_ms: 5 };
  const target = resumeTarget(pane, [shell]);
  const exec = async () => {
    shell.created_ms++;
    return { code: 0, stdout: "1" };
  };
  resetHerdrStubs({ panes: [{ ...pane, tab: "hidden" }], terminals: [shell], isChecking: false, exec });
  await refreshBackground();
  assert.deepEqual(visibleAgents(), []);
  await resumeInPane(target, createMockCx());
  assert.equal(getHerdrCalls().exec.length, 1);
  assert.deepEqual(getHerdrCalls().hc, []);
});

test("an agent inside Bash takes precedence over a matching terminal, even during a Show click", async () => {
  const all = [term, { ...term, address: "box/t2", program: { key: "codex", agent: true } }];
  const view = {}, cx = createMockCx(), target = resumeTarget(pane, all);
  let live = "1";
  const exec = async () => ({ code: 0, stdout: live });
  resetHerdrStubs({ panes: [{ ...pane, tab: "hidden" }], terminals: all, isChecking: false, exec });
  await refreshBackground();
  assert.equal(confirmedPanes()[0].program.key, "codex");
  const header = () => checkShell(view, cx, pane, all);
  assert.equal(resumeTarget(header(), all), null);
  await Promise.all(cx.spawned);
  assert.equal(header().program.key, "codex");
  live = "0";
  cx.intervals[0].fn(cx);
  await Promise.all(cx.spawned);
  assert.equal(resumeTarget(header(), all).existing, "box/t2");
  live = "1";
  await resumeInPane(target, cx);
  assert.deepEqual(getHerdrCalls().run, []);
  live = "0";
  await resumeInPane(target, cx);
  assert.deepEqual(getHerdrCalls().run, [{ name: "terminal.show", args: { pane: "p1", terminal: "box/t2" } }]);
  assert.deepEqual(getHerdrCalls().hc, []);
  // When the other terminal exits the header must check again before offering Resume.
  all.pop();
  assert.equal(resumeTarget(header(), all), null);
  await Promise.all(cx.spawned);
  assert.deepEqual(resumeTarget(header(), all), resumeTarget(pane, [term]));
});

test("Show requires one exact live agent on this machine and never silently becomes Resume", async () => {
  const agent = { ...term, address: "box/t2", program: { key: "codex", agent: true } };
  const agents = [term, agent,
    { ...agent, address: "box/t3", labels: { ...labels, "ork.harness": "claude-code" } },
    { ...agent, address: "other/t2" }];
  const target = resumeTarget(pane, agents);
  assert.equal(target.existing, "box/t2");
  assert.equal(resumeTarget(pane, [...agents, { ...agent, address: "box/t4" }]), null);
  assert.equal(resumeTarget(pane, [{ ...term, machine: "other" }]), null);
  resetHerdrStubs({ panes: [pane], terminals: [term] });
  await resumeInPane(target, createMockCx());
  assert.deepEqual(getHerdrCalls().exec, []);
  assert.deepEqual(getHerdrCalls().hc, []);
});

test("only show the child that was created under this shell on this machine", async () => {
  for (const parent of ["box/t1", "box/t8"]) {
    const all = [term];
    const exec = async () => ({ code: 0, stdout: "0" });
    const hc = async () => {
      all.push({ address: "box/t2", parent, labels, state: "live" });
      return { code: 0, stdout: JSON.stringify({ address: "box/t2" }) };
    };
    resetHerdrStubs({ panes: [pane], terminals: all, exec, hc });
    await resumeInPane(resumeTarget(pane, all), createMockCx());
    assert.equal(getHerdrCalls().hc.length, 1);
    assert.deepEqual(getHerdrCalls().run, parent === term.address
      ? [{ name: "terminal.show", args: { pane: "p1", terminal: "box/t2" } }] : []);
  }
});

test("a restored Antigravity shell cannot launch a second copy, including during startup", async () => {
  const shell = { ...term, labels: { ...labels, "ork.harness": "antigravity" } };
  const target = resumeTarget(pane, [shell]);
  assert.equal(resumeTarget(pane, [{ ...shell, pid: null, foreground: null }]), null);
  for (const stdout of ["1", "", "unknown"]) {
    const exec = async (cmd, args) => {
      assert.equal(args.at(-1), "agy");
      return { code: 0, stdout };
    };
    resetHerdrStubs({ panes: [pane], terminals: [shell], isChecking: false, exec });
    const cx = createMockCx(), view = {};
    checkShell(view, cx, pane, [shell]);
    await Promise.all(cx.spawned);
    const shown = checkShell(view, cx, pane, [shell]);
    if (stdout === "1") assert.equal(shown.program.key, "agy");
    assert.equal(resumeTarget(shown, [shell]), null);
    await resumeInPane(target, cx);
    assert.deepEqual(getHerdrCalls().hc, []);
  }
});

test("a successful launch with delayed terminal metadata cannot be retried immediately", async () => {
  const exec = async () => ({ code: 0, stdout: "0" });
  const hc = async () => ({ code: 0, stdout: '{"address":"box/t7"}' });
  resetHerdrStubs({ panes: [pane], terminals: [term], exec, hc });
  const target = resumeTarget(pane, [term]);
  await resumeInPane(target, createMockCx());
  await resumeInPane(target, createMockCx());
  assert.equal(getHerdrCalls().hc.length, 1);
});

// Herdr cancels the running calls of a mod copy that is closed: their promises never settle.

import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";

import { runCoalescedOrkJson, STATUS_READ } from "../shared/controller.js";
import { collectElementTexts, createMockCx, resetHerdrStubs } from "./helpers/herdr-stubs.js";

const { resumeButton, resumeInPane, resumeTarget } = await import("../shared/resume.js");

const hooks = (execFn) => ({ execFn, homeDir: "/home/u", appHomeDir: "/home/u/.config/herdr-app" });
const answer = async () => ({ code: 0, stdout: '{"sessions":[]}' });
const cancelled = () => new Promise(() => {});

describe("a closed mod copy", () => {
  it("does not hold up the requests of another copy", async () => {
    void runCoalescedOrkJson({}, hooks(cancelled), STATUS_READ);
    const other = runCoalescedOrkJson({}, hooks(answer), STATUS_READ);
    assert.deepEqual(await Promise.race([other, sleep(1000, "no answer")]), { sessions: [] });
  });

  it("prevents a duplicate across mod copies until a cancelled launch expires", async (t) => {
    const program = { key: "zsh", name: "zsh", shell: true, agent: false };
    const pane = { pane: "p1", terminal: "t1", cwd: "/work/app", program };
    const labels = {
      "ork.session": "87654321-4321-1234-8765-abcdef123456",
      "ork.harness": "codex",
      "ork.name": "deimos-b2",
    };
    const shell = { address: "t1", pid: 7, state: "live", cwd: "/work/app", labels };
    resetHerdrStubs({ panes: [pane], terminals: [shell], exec: cancelled });
    const other = await import("../shared/resume.js?second");
    const target = resumeTarget(pane, [shell]);
    const shown = () => collectElementTexts(resumeButton(target, {})).join(" ");
    t.mock.timers.enable({ apis: ["Date"], now: Date.now() });
    void resumeInPane(target, createMockCx());
    assert.match(shown(), /Resuming/u);
    assert.match(collectElementTexts(other.resumeButton(target, {})).join(" "), /Resuming/u);
    t.mock.timers.tick(30_000);
    assert.match(shown(), /Resume deimos/u);
  });
});

it("one copy that asks twice at a time makes one request", async () => {
  let calls = 0;
  const view = {};
  const counted = hooks(async () => {
    calls += 1;
    return answer();
  });
  await Promise.all([
    runCoalescedOrkJson(view, counted, STATUS_READ),
    runCoalescedOrkJson(view, counted, STATUS_READ),
  ]);
  assert.equal(calls, 1);
});

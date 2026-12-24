import assert from "node:assert/strict";
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { createTuiPlugin } from "../tui.js";

function makeFakeOrk(dir, body) {
  const orkPath = join(dir, "fake-ork.cjs");
  const logPath = join(dir, "calls.jsonl");
  const script = [
    "#!/usr/bin/env node",
    'const { appendFileSync, readFileSync } = require("node:fs");',
    "const input = readFileSync(0, 'utf8');",
    "const event = input ? JSON.parse(input) : null;",
    "const { ORK_OPENCODE_SOCKET: socket = null, OPENCODE_SESSION_ID: own = null } = process.env;",
    "const row = { args: process.argv.slice(2), socket, own, pid: process.pid, event };",
    `appendFileSync(${JSON.stringify(logPath)}, JSON.stringify(row) + "\\n");`,
    body,
  ].join("\n");
  writeFileSync(orkPath, script, "utf8");
  chmodSync(orkPath, 0o755);
  const readCalls = () => {
    if (!existsSync(logPath)) return [];
    return readFileSync(logPath, "utf8")
      .trim()
      .split("\n")
      .filter(Boolean)
      .map((line) => JSON.parse(line));
  };
  return { orkPath, readCalls };
}

function makeCtx({ cwd = "/work/app", initialRoute = { type: "home" }, existing = [], roots = {} } = {}) {
  let route = initialRoute;
  const listeners = new Set();
  const synthetics = [];
  const list = [...existing];
  const ctx = {
    location: { directory: cwd },
    ui: {
      router: {
        current: () => route,
      },
    },
    data: {
      listen: (fn) => {
        listeners.add(fn);
        return () => listeners.delete(fn);
      },
      session: {
        list: () => list.map((id) => ({ id })),
        root: (id) => roots[id] ?? id,
      },
    },
    client: {
      session: {
        synthetic: async (payload) => {
          synthetics.push(payload);
        },
      },
    },
    navigate(next) {
      route = next;
      for (const fn of listeners) fn({ type: "route" });
    },
    addExisting(id) {
      if (!list.includes(id)) list.push(id);
    },
    synthetics,
  };
  return ctx;
}

async function waitFor(predicate, timeoutMs = 4000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (await predicate()) return;
    await new Promise((r) => setTimeout(r, 15));
  }
  throw new Error("timed out waiting for condition");
}

test("tui reports SessionStart, sub-agent root, /new clear vs existing switch, waking and cleanup", async () => {
  const dir = mkdtempSync(join(tmpdir(), "ork-tui-test-"));
  try {
    const { orkPath, readCalls } = makeFakeOrk(dir, "process.exit(0);");
    const ctx = makeCtx({
      existing: ["ses_existing"],
      roots: { ses_sub: "ses_1" },
    });
    const plugin = createTuiPlugin({ orkPath, pollMs: 10 });
    const cleanup = plugin.setup(ctx);

    assert.equal(readCalls().length, 0);

    // First prompt creates ses_1 on screen.
    ctx.navigate({ type: "session", sessionID: "ses_1" });
    await waitFor(() => readCalls().length === 1);
    const first = readCalls()[0];
    assert.deepEqual(first.args, ["hook", "opencode"]);
    assert.equal(first.event.side, "window");
    assert.equal(first.event.hook_event_name, "SessionStart");
    assert.equal(first.event.session_id, "ses_1");
    assert.equal(first.own, "ses_1");
    assert.equal(first.event.source, "startup");
    assert.equal(first.event.cwd, "/work/app");
    assert.ok(first.socket && Buffer.byteLength(first.socket) < 104);

    // Socket directory is private (0700).
    const sockDir = join(first.socket, "..");
    assert.equal(statSync(sockDir).mode & 0o777, 0o700);

    // Viewing a sub-agent session on screen counts as its root session (no extra start/end).
    ctx.navigate({ type: "session", sessionID: "ses_sub" });
    await new Promise((r) => setTimeout(r, 50));
    assert.equal(readCalls().length, 1);

    // Waking over ORK_OPENCODE_SOCKET calls ctx.client.session.synthetic for the root session on screen.
    await new Promise((resolve, reject) => {
      const client = createConnection(first.socket, () => {
        const msg = {
          type: "user",
          from: "peer-01",
          message: { role: "user", content: "This is from ork: message 1" },
        };
        client.end(`${JSON.stringify(msg)}\n`, resolve);
      });
      client.on("error", reject);
    });
    await waitFor(() => ctx.synthetics.length === 1);
    assert.deepEqual(ctx.synthetics[0], {
      sessionID: "ses_1",
      text: "This is from ork: message 1",
    });

    // /new goes to home -> SessionEnd(clear), then a new session -> SessionStart(clear).
    ctx.navigate({ type: "home" });
    ctx.navigate({ type: "session", sessionID: "ses_2" });
    await waitFor(() => readCalls().length === 3);
    assert.equal(readCalls()[1].event.hook_event_name, "SessionEnd");
    assert.equal(readCalls()[1].event.session_id, "ses_1");
    assert.equal(readCalls()[1].event.reason, "clear");
    assert.equal(readCalls()[2].event.hook_event_name, "SessionStart");
    assert.equal(readCalls()[2].event.session_id, "ses_2");
    assert.equal(readCalls()[2].event.source, "clear");

    // Going to home and picking an already-existing session is NOT a clear takeover.
    ctx.navigate({ type: "home" });
    ctx.navigate({ type: "session", sessionID: "ses_existing" });
    await waitFor(() => readCalls().length === 5);
    assert.equal(readCalls()[3].event.reason, "clear");
    assert.equal(readCalls()[4].event.session_id, "ses_existing");
    assert.equal(readCalls()[4].event.source, "startup");

    // Direct switch from ses_existing to ses_1 is a plain end and start.
    ctx.navigate({ type: "session", sessionID: "ses_1" });
    await waitFor(() => readCalls().length === 7);
    assert.equal(readCalls()[5].event.hook_event_name, "SessionEnd");
    assert.equal(readCalls()[5].event.session_id, "ses_existing");
    assert.equal(readCalls()[5].event.reason, "other");
    assert.equal(readCalls()[6].event.hook_event_name, "SessionStart");
    assert.equal(readCalls()[6].event.session_id, "ses_1");
    assert.equal(readCalls()[6].event.source, "startup");

    // Closing the window sends SessionEnd and removes the private socket directory.
    await cleanup();
    assert.equal(readCalls().length, 8);
    assert.equal(readCalls()[7].event.hook_event_name, "SessionEnd");
    assert.equal(readCalls()[7].event.session_id, "ses_1");
    assert.equal(readCalls()[7].event.reason, "other");
    assert.equal(existsSync(sockDir), false);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("tui keeps socket path under 104 bytes with a long TMPDIR and kills a hanging ork", async () => {
  const dir = mkdtempSync(join(tmpdir(), "ork-tui-hang-"));
  try {
    const { orkPath, readCalls } = makeFakeOrk(dir, "setTimeout(() => {}, 30000);");
    const longTmp = join(dir, "a".repeat(110));
    const ctx = makeCtx({ initialRoute: { type: "session", sessionID: "ses_hang" } });
    const plugin = createTuiPlugin({ orkPath, timeoutMs: 1200, tmpDir: longTmp, pollMs: 50 });

    const started = Date.now();
    const cleanup = plugin.setup(ctx);
    await waitFor(() => readCalls().length === 1);
    const { pid, socket } = readCalls()[0];
    assert.ok(socket && Buffer.byteLength(socket) < 104);

    // Wait for the timeout to kill the hung fake-ork process well before 30s.
    await waitFor(() => {
      try {
        process.kill(pid, 0);
        return false;
      } catch {
        return true;
      }
    });
    await cleanup();
    assert.ok(Date.now() - started < 6000);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
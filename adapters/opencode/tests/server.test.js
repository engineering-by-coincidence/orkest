import assert from "node:assert/strict";
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { createServerPlugin } from "../server.js";

function makeFakeOrk(dir, body) {
  const orkPath = join(dir, "fake-ork.cjs");
  const logPath = join(dir, "server-calls.jsonl");
  const script = [
    "#!/usr/bin/env node",
    'const { appendFileSync, readFileSync } = require("node:fs");',
    "const raw = readFileSync(0, 'utf8');",
    "const event = raw ? JSON.parse(raw) : null;",
    `appendFileSync(${JSON.stringify(logPath)}, JSON.stringify({ pid: process.pid, event }) + "\\n");`,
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

function makeServerCtx({ cwd = "/work/app", sessions = {} } = {}) {
  const sessionHooks = new Map();
  const toolHooks = new Map();
  const synthetics = [];
  const busQueue = [];
  let busWake = null;

  const pushEvent = (ev) => {
    busQueue.push(ev);
    if (busWake) {
      const wake = busWake;
      busWake = null;
      wake();
    }
  };

  return {
    location: { directory: cwd },
    sessionHooks,
    toolHooks,
    synthetics,
    pushEvent,
    session: {
      hook: async (name, fn) => {
        sessionHooks.set(name, fn);
        return { dispose: () => sessionHooks.delete(name) };
      },
      get: async ({ sessionID }) => sessions[sessionID] ?? { id: sessionID },
      synthetic: async (payload) => {
        synthetics.push(payload);
      },
    },
    tool: {
      hook: async (name, fn) => {
        toolHooks.set(name, fn);
        return { dispose: () => toolHooks.delete(name) };
      },
    },
    event: {
      subscribe: ({ signal } = {}) => ({
        async *[Symbol.asyncIterator]() {
          while (!signal?.aborted) {
            if (busQueue.length > 0) {
              yield busQueue.shift();
              continue;
            }
            await new Promise((resolve) => {
              busWake = resolve;
              signal?.addEventListener("abort", resolve, { once: true });
            });
          }
        },
      }),
    },
  };
}

async function waitFor(predicate, timeoutMs = 4000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (await predicate()) return;
    await new Promise((r) => setTimeout(r, 15));
  }
  throw new Error("timed out waiting for condition");
}

test("server reports turns, model/effort, refusals, sub-agents, compaction and events", async () => {
  const dir = mkdtempSync(join(tmpdir(), "ork-srv-test-"));
  try {
    const responder = `
      const out = (hookEventName, extra) => console.log(JSON.stringify({ hookSpecificOutput: { hookEventName, ...extra } }));
      if (event.hook_event_name === "UserPromptSubmit" && event.wait_for_window) {
        out("UserPromptSubmit", { additionalContext: "GUIDE" });
      } else if (event.hook_event_name === "PreToolUse" && event.tool_input?.command === "cargo test") {
        out("PreToolUse", { permissionDecision: "deny", permissionDecisionReason: "use ork gate -- cargo test" });
      } else if (event.hook_event_name === "Stop") {
        out("Stop", { additionalContext: "MAIL_AT_STOP" });
      } else if (event.hook_event_name === "SessionStart" && event.source === "compact") {
        out("SessionStart", { additionalContext: "COMPACT_GUIDE" });
      }
    `;
    const { orkPath, readCalls } = makeFakeOrk(dir, responder);
    const ctx = makeServerCtx({
      sessions: {
        ses_1: { id: "ses_1", agent: "build" },
        ses_child: { id: "ses_child", parentID: "ses_1", agent: "general" },
      },
    });
    const cleanup = await createServerPlugin({ orkPath }).setup(ctx);

    // First prompt injects GUIDE with resume: false and waits for window once.
    await ctx.sessionHooks.get("prompt")({ sessionID: "ses_1", prompt: { text: "hi" } });
    // experimental.step right after prompt does not duplicate UserPromptSubmit.
    await ctx.sessionHooks.get("experimental.step")({ sessionID: "ses_1", first: true });
    assert.equal(readCalls().length, 1);
    assert.equal(readCalls()[0].event.side, "server");
    assert.equal(readCalls()[0].event.hook_event_name, "UserPromptSubmit");
    assert.equal(readCalls()[0].event.wait_for_window, true);
    assert.deepEqual(ctx.synthetics[0], { sessionID: "ses_1", text: "GUIDE", resume: false });

    // Second prompt sets wait_for_window: false.
    await ctx.sessionHooks.get("prompt")({ sessionID: "ses_1", prompt: { text: "next" } });
    assert.equal(readCalls()[1].event.wait_for_window, false);

    // context reports model and effort once, and attaches them to later events.
    const model = { providerID: "openrouter", id: "qwen-coder", variant: "high" };
    await ctx.sessionHooks.get("context")({ sessionID: "ses_1", model });
    await ctx.sessionHooks.get("context")({ sessionID: "ses_1", model });
    assert.equal(readCalls().length, 3);
    assert.equal(readCalls()[2].event.model, "openrouter/qwen-coder");
    assert.deepEqual(readCalls()[2].event.effort, { level: "high" });

    // Direct and Code Mode shell commands hit the gate; heavy ones throw Error(reason).
    await assert.rejects(
      () =>
        ctx.toolHooks.get("execute.before")({
          tool: "shell",
          codemode: true,
          sessionID: "ses_1",
          input: { command: "cargo test" },
        }),
      /use ork gate -- cargo test/,
    );
    await ctx.toolHooks.get("execute.before")({
      tool: "shell",
      codemode: false,
      sessionID: "ses_1",
      input: { command: "cargo check" },
    });
    // Non-shell tool is ignored in execute.before, reported in execute.after.
    const beforeReadCount = readCalls().length;
    await ctx.toolHooks.get("execute.before")({
      tool: "read",
      sessionID: "ses_1",
      input: { path: "README.md" },
    });
    assert.equal(readCalls().length, beforeReadCount);
    await ctx.toolHooks.get("execute.after")({
      tool: "read",
      sessionID: "ses_1",
      status: "completed",
    });
    assert.equal(readCalls().at(-1).event.hook_event_name, "PostToolUse");
    assert.equal(readCalls().at(-1).event.model, "openrouter/qwen-coder");

    // experimental.idle sends Stop and injects returned mail WITHOUT resume: false.
    await ctx.sessionHooks.get("experimental.idle")({ sessionID: "ses_1", background: [] });
    assert.equal(readCalls().at(-1).event.hook_event_name, "Stop");
    assert.deepEqual(ctx.synthetics.at(-1), { sessionID: "ses_1", text: "MAIL_AT_STOP" });
    assert.deepEqual(readCalls().at(-1).event.background_tasks, []);
    // One that still has a sub-agent at work names it.
    const background = [
      { kind: "subagent", sessionID: "ses_1", childSessionID: "ses_child", agent: "General" },
      { kind: "shell", sessionID: "ses_1", id: "sh_1" },
    ];
    await ctx.sessionHooks.get("experimental.idle")({ sessionID: "ses_1", background });
    assert.deepEqual(readCalls().at(-1).event.background_tasks, [
      { id: "ses_child", type: "subagent", status: "running" },
    ]);

    // Sub-agent tool call and lifecycle resolve parentID -> session_id: ses_1, agent_id: ses_child.
    ctx.pushEvent({ type: "session.execution.started", data: { sessionID: "ses_child" } });
    await waitFor(() => readCalls().some((c) => c.event.hook_event_name === "SubagentStart"));
    const subStart = readCalls().find((c) => c.event.hook_event_name === "SubagentStart").event;
    assert.equal(subStart.session_id, "ses_1");
    assert.equal(subStart.agent_id, "ses_child");
    assert.equal(subStart.agent_type, "general");

    await ctx.toolHooks.get("execute.before")({
      tool: "shell",
      sessionID: "ses_child",
      input: { command: "ls" },
    });
    assert.equal(readCalls().at(-1).event.session_id, "ses_1");
    assert.equal(readCalls().at(-1).event.agent_id, "ses_child");

    // Permission, failed, interrupted and compaction bus events.
    ctx.pushEvent({ type: "permission.asked", data: { sessionID: "ses_1" } });
    await waitFor(() => readCalls().at(-1).event.hook_event_name === "PermissionRequest");
    ctx.pushEvent({ type: "permission.replied", data: { sessionID: "ses_1", reply: "once" } });
    await waitFor(() => readCalls().at(-1).event.hook_event_name === "PostToolUse");
    const error = { type: "provider.free-limit", message: "Free usage limit reached." };
    ctx.pushEvent({ type: "session.execution.failed", data: { sessionID: "ses_1", error } });
    ctx.pushEvent({ type: "session.execution.interrupted", data: { sessionID: "ses_1" } });
    ctx.pushEvent({ type: "session.compaction.ended", data: { sessionID: "ses_1" } });
    ctx.pushEvent({ type: "session.execution.succeeded", data: { sessionID: "ses_child" } });
    await waitFor(() => readCalls().some((c) => c.event.hook_event_name === "SubagentStop"));

    const names = readCalls().map((c) => c.event.hook_event_name);
    for (const expected of ["PermissionRequest", "StopFailure", "Interrupt", "SubagentStop"]) {
      assert.ok(names.includes(expected), `missing ${expected} in ${names}`);
    }
    const failed = readCalls().find((c) => c.event.hook_event_name === "StopFailure").event;
    assert.equal(failed.error, error.message);
    assert.deepEqual(ctx.synthetics.at(-1), {
      sessionID: "ses_1",
      text: "COMPACT_GUIDE",
      resume: false,
    });

    await cleanup();
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("server kills a hanging ork and lets commands and prompts proceed on any ork failure", async () => {
  const dir = mkdtempSync(join(tmpdir(), "ork-srv-hang-"));
  try {
    const { orkPath, readCalls } = makeFakeOrk(dir, "setTimeout(() => {}, 30000);");
    const ctx = makeServerCtx();
    const cleanup = await createServerPlugin({ orkPath, timeoutMs: 1200 }).setup(ctx);

    await ctx.sessionHooks.get("prompt")({ sessionID: "ses_1", prompt: { text: "go" } });
    assert.equal(readCalls().length, 1);
    const hungPid = readCalls()[0].pid;
    await waitFor(() => {
      try {
        process.kill(hungPid, 0);
        return false;
      } catch {
        return true;
      }
    });

    // Crashing ork (exit 1 with invalid text) before a shell command lets the command run.
    const crash = makeFakeOrk(join(dir), "process.stdout.write('not-json'); process.exit(1);");
    const ctx2 = makeServerCtx();
    const cleanup2 = await createServerPlugin({ orkPath: crash.orkPath }).setup(ctx2);
    await ctx2.toolHooks.get("execute.before")({
      tool: "shell",
      sessionID: "ses_1",
      input: { command: "cargo test" },
    });

    await cleanup();
    await cleanup2();
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

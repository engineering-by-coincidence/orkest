import { chmodSync, mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { callOrk } from "./ork.js";

const MAX_SOCKET_BYTES = 103;
const POLL_MS = 100;

function makeSocketDir(preferredTmp) {
  const candidates = [preferredTmp ?? tmpdir(), "/tmp"];
  for (const base of candidates) {
    if (!base) continue;
    if (Buffer.byteLength(join(base, "ork-000000", "s")) > MAX_SOCKET_BYTES) continue;
    try {
      const dir = mkdtempSync(join(base, "ork-"));
      chmodSync(dir, 0o700);
      const socketPath = join(dir, "s");
      if (Buffer.byteLength(socketPath) <= MAX_SOCKET_BYTES) {
        return { dir, socketPath };
      }
      rmSync(dir, { recursive: true, force: true });
    } catch {}
  }
  return null;
}

function parseWakeText(line) {
  const trimmed = line.trim();
  if (!trimmed) return null;
  try {
    const parsed = JSON.parse(trimmed);
    const text = parsed?.message?.content ?? parsed?.text;
    return typeof text === "string" && text.length > 0 ? text : null;
  } catch {
    return null;
  }
}

export function createTuiPlugin(defaults = {}) {
  return {
    id: "ork",
    setup(ctx) {
      const cwd = ctx?.location?.directory ?? process.cwd();
      const pollMs = defaults.pollMs ?? POLL_MS;
      const socketInfo = makeSocketDir(defaults.tmpDir);
      const hookEnv = {
        ...defaults.env,
        ...(socketInfo ? { ORK_OPENCODE_SOCKET: socketInfo.socketPath } : {}),
      };

      let active = null;
      let clearedId = null;
      let existingAtClear = new Set();
      const seenSessions = new Set();
      let closed = false;
      let chain = Promise.resolve();

      const knownIds = () => {
        const ids = new Set(seenSessions);
        try {
          for (const item of ctx?.data?.session?.list?.() ?? []) {
            if (typeof item?.id === "string") ids.add(item.id);
          }
        } catch {}
        return ids;
      };

      for (const id of knownIds()) seenSessions.add(id);

      const rootOf = (sessionID) => {
        if (typeof sessionID !== "string" || !sessionID) return null;
        try {
          return ctx?.data?.session?.root?.(sessionID) || sessionID;
        } catch {
          return sessionID;
        }
      };

      const send = (event) => {
        // The id tells ork which session the socket leads to.
        const opts = { ...defaults, env: { ...hookEnv, OPENCODE_SESSION_ID: event.session_id } };
        chain = chain.then(() => callOrk({ side: "window", cwd, ...event }, opts)).catch(() => null);
        return chain;
      };

      const server = socketInfo
        ? createServer((conn) => {
            let buffer = "";
            const handleLines = (flush) => {
              const parts = buffer.split("\n");
              buffer = flush ? "" : (parts.pop() ?? "");
              for (const part of parts) {
                const text = parseWakeText(part);
                if (!text || !active) continue;
                try {
                  Promise.resolve(
                    ctx?.client?.session?.synthetic?.({ sessionID: active, text }),
                  ).catch(() => {});
                } catch {}
              }
            };
            conn.setEncoding("utf8");
            conn.on("error", () => {});
            conn.on("data", (chunk) => {
              buffer += chunk;
              handleLines(false);
            });
            conn.on("end", () => handleLines(true));
          })
        : null;

      if (server && socketInfo) {
        server.on("error", () => {});
        try {
          server.listen(socketInfo.socketPath);
          server.unref?.();
        } catch {}
      }

      const look = () => {
        if (closed) return;
        let route;
        try {
          route = ctx?.ui?.router?.current?.();
        } catch {
          return;
        }
        if (!route || typeof route !== "object") return;

        if (route.type === "home") {
          if (active) {
            const ended = active;
            active = null;
            clearedId = ended;
            existingAtClear = knownIds();
            send({ hook_event_name: "SessionEnd", session_id: ended, reason: "clear" });
          }
          return;
        }

        if (route.type !== "session") return;
        const next = rootOf(route.sessionID);
        if (!next || next === active) return;

        if (active) {
          send({ hook_event_name: "SessionEnd", session_id: active, reason: "other" });
        }
        const isClear = clearedId !== null && !existingAtClear.has(next);
        clearedId = null;
        existingAtClear = new Set();
        active = next;
        seenSessions.add(next);
        send({
          hook_event_name: "SessionStart",
          session_id: next,
          source: isClear ? "clear" : "startup",
        });
      };

      look();
      const timer = setInterval(look, pollMs);
      timer.unref?.();

      let unlisten = null;
      try {
        unlisten = ctx?.data?.listen?.(() => look());
      } catch {}

      return async () => {
        if (closed) return;
        closed = true;
        clearInterval(timer);
        if (typeof unlisten === "function") {
          try {
            unlisten();
          } catch {}
        }
        if (server) {
          try {
            server.close();
          } catch {}
        }
        if (socketInfo) {
          try {
            rmSync(socketInfo.dir, { recursive: true, force: true });
          } catch {}
        }
        const farewell = active ?? clearedId;
        active = null;
        clearedId = null;
        if (farewell) {
          await send({ hook_event_name: "SessionEnd", session_id: farewell, reason: "other" });
        } else {
          await chain;
        }
      };
    },
  };
}

export default createTuiPlugin();
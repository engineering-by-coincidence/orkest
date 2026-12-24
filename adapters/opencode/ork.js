import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";

const CONFIG_URL = new URL("./ork.json", import.meta.url);

export const TIMEOUT_MS = 10_000;
export const BEFORE_TOOL_TIMEOUT_MS = 60_000;

export function readOrkPath(configUrl = CONFIG_URL) {
  try {
    const parsed = JSON.parse(readFileSync(configUrl, "utf8"));
    return typeof parsed?.ork === "string" && parsed.ork.length > 0 ? parsed.ork : null;
  } catch {
    return null;
  }
}

export function callOrk(event, options = {}) {
  const program = options.orkPath ?? readOrkPath(options.configUrl);
  if (!program) return Promise.resolve(null);
  const timeoutMs = options.timeoutMs ?? TIMEOUT_MS;
  const env = options.env ? { ...process.env, ...options.env } : process.env;

  return new Promise((resolve) => {
    let settled = false;
    let timer = null;
    let child = null;
    const chunks = [];

    const finish = (value) => {
      if (settled) return;
      settled = true;
      if (timer) clearTimeout(timer);
      resolve(value);
    };

    try {
      child = spawn(program, ["hook", "opencode"], {
        env,
        stdio: ["pipe", "pipe", "ignore"],
      });
    } catch {
      finish(null);
      return;
    }

    timer = setTimeout(() => {
      try {
        child.kill("SIGKILL");
      } catch {}
      child.stdin?.destroy();
      child.stdout?.destroy();
      finish(null);
    }, timeoutMs);
    timer.unref?.();

    child.on("error", () => finish(null));
    child.stdin.on("error", () => {});
    child.stdout.on("error", () => {});
    child.stdout.on("data", (chunk) => chunks.push(chunk));
    child.on("close", (code, signal) => {
      if (settled || code !== 0 || signal) {
        finish(null);
        return;
      }
      const text = Buffer.concat(chunks).toString("utf8").trim();
      if (!text) {
        finish(null);
        return;
      }
      try {
        finish(JSON.parse(text));
      } catch {
        finish(null);
      }
    });

    try {
      child.stdin.end(JSON.stringify(event));
    } catch {
      finish(null);
    }
  });
}

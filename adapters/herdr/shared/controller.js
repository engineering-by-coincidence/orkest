// Shared `ork` CLI transport, coalesced polling, telemetry publishing, messaging, and launches.
// Takes Herdr hooks as parameters or uses `herdr` only through callers so Node tests can stub it.

import { buildLaunchArgv, cleanText } from "./identity.js";
import { buildTelemetrySnapshot } from "./model.js";
import { orkCandidates } from "./ork-bin.js";
import { activeUsage } from "./quota-live.js";

export const STATUS_READ = Object.freeze(["status", "--json"]);
export const QUOTA_CACHED_READ = Object.freeze(["quota", "--json", "--cached"]);
export const QUOTA_AUTO_READ = Object.freeze(["quota", "--json"]);
export const QUOTA_REFRESH_READ = Object.freeze(["quota", "--json", "--refresh"]);
export const QUOTA_TTL_MS = 45_000;
export const QUOTA_TIMEOUT_MS = 45_000;
export const POLL_MS = 5000;

const readFlights = new Map();

export function parseJsonSafe(raw) {
  if (typeof raw !== "string" || !raw.trim()) return null;
  try {
    return JSON.parse(raw);
  } catch {
    return null;
  }
}

export function isQuotaSnapshot(data) {
  return Boolean(data && typeof data === "object" && Array.isArray(data.accounts));
}

export function usageStamp(ms) {
  const stamp = new Date(ms);
  const hh = String(stamp.getHours()).padStart(2, "0");
  const mm = String(stamp.getMinutes()).padStart(2, "0");
  return `${stamp.getMonth() + 1}/${stamp.getDate()} · ${hh}:${mm}`;
}

function findLayoutNode(node, id) {
  if (node?.id === id) return node;
  for (const child of Array.isArray(node?.children) ? node.children : []) {
    const found = findLayoutNode(child, id);
    if (found) return found;
  }
  return null;
}

function layoutHasMod(node, modName) {
  if (!node || typeof node !== "object") return false;
  if (node.content?.mod === modName) return true;
  return Array.isArray(node.children) && node.children.some((c) => layoutHasMod(c, modName));
}

function isModShownInLayout(node, modName) {
  if (!node || typeof node !== "object" || node.hidden === true) return false;
  if (node.content?.mod === modName) return true;
  if (!Array.isArray(node.children) || node.children.length === 0) return false;
  if (node.type === "stack") {
    const activeChild = node.active
      ? node.children.find((child) => child?.id === node.active)
      : node.children[0];
    return isModShownInLayout(activeChild, modName);
  }
  return node.children.some((child) => isModShownInLayout(child, modName));
}

export function isOrkPanelShown({
  isBare = false,
  overlayId = "",
  root = null,
  panesList = [],
  spacesList = [],
  windowInfo = null,
} = {}) {
  if (windowInfo?.visible === false) return false;
  if (overlayId) return true;
  if (!isBare) {
    const modPanes = Array.isArray(panesList) ? panesList.filter((p) => p?.mod === "ork") : [];
    if (modPanes.length > 0) {
      const activeSpace = Array.isArray(spacesList) ? spacesList.find((s) => s?.active) : null;
      const activeTab = activeSpace?.tabs?.find((t) => t?.active);
      return activeTab ? modPanes.some((p) => p.tab === activeTab.id) : true;
    }
    return true;
  }
  const panel = findLayoutNode(root, "panel");
  if (panel) {
    if (panel.hidden) return false;
    const body = findLayoutNode(panel, "panel-body");
    if (body && "active" in body) return body.active === "ork";
    return true;
  }
  if (layoutHasMod(root, "ork")) return isModShownInLayout(root, "ork");
  return !root || typeof root !== "object" || Object.keys(root).length === 0;
}

function isMutationArgs(args) {
  return (
    (args[0] === "mail" && args[1] === "send") ||
    (args[0] === "run" && args[1] === "steer")
  );
}

export function resolveOrkBin(view, homeDir = "") {
  return view?.orkBin || orkCandidates(homeDir)[0] || "ork";
}

export async function execOrkFor(view, execFn, homeDir, args, timeout = 8000) {
  const candidates = view.orkBin ? [view.orkBin] : orkCandidates(homeDir);
  for (const bin of candidates) {
    try {
      const result = await execFn(bin, [...args], { timeout });
      if (result && result.code !== -1) {
        view.orkBin = bin;
        return result;
      }
    } catch {
      if (isMutationArgs(args)) throw new Error("Delivery unconfirmed");
    }
  }
  return { code: 1, stdout: "", stderr: "ork CLI not found" };
}

export async function runOrkJsonFor(view, execFn, homeDir, args, timeout = 7000) {
  const result = await execOrkFor(view, execFn, homeDir, args, timeout);
  if (result?.code !== 0) return null;
  return parseJsonSafe(result?.stdout);
}

function isCoalescibleRead(args) {
  return (
    Array.isArray(args) &&
    ((args[0] === "status" && args.includes("--json")) ||
      (args[0] === "quota" && args.includes("--json")))
  );
}

export function runCoalescedOrkJson(view, { execFn, homeDir, appHomeDir }, args, timeout = 7000) {
  if (!isCoalescibleRead(args)) return runOrkJsonFor(view, execFn, homeDir, args, timeout);
  const key = JSON.stringify([view.orkBin || "", homeDir, appHomeDir, args]);
  const existing = readFlights.get(key);
  if (existing) return existing;
  const promise = (async () => {
    try {
      return await runOrkJsonFor(view, execFn, homeDir, args, timeout);
    } finally {
      if (readFlights.get(key) === promise) readFlights.delete(key);
    }
  })();
  readFlights.set(key, promise);
  return promise;
}

export function publishTelemetryFor(view, { setSharedFn, terminalsFn }) {
  const termList = terminalsFn();
  const snapshot = buildTelemetrySnapshot(view.statusData, view.quotaAccounts, termList);
  snapshot.quotaFailed = Boolean(view.quotaFailed);
  const quotaSource = view.quotaRaw === undefined ? undefined : view.quotaRaw;
  snapshot.byTerminal = Object.fromEntries(
    termList.map((term) => [term.address, activeUsage(term, quotaSource, view.statusData)]),
  );
  const serialized = JSON.stringify(snapshot);
  if (serialized === view.lastTelemetryJson) return;
  view.lastTelemetryJson = serialized;
  setSharedFn("ork.telemetry", snapshot);
}

function safeTrailingTextArg(text) {
  const safe = text === "-" ? "- " : text;
  return safe.startsWith("-") ? ["--", safe] : [safe];
}

export async function deliverAgentMessage(
  view,
  { hcFn, execFn, homeDir },
  row,
  rawText,
  { mailOnly = false } = {},
) {
  const text = String(rawText || "").trim();
  if (!row || !text) return { ok: false, message: "" };

  if (row.kind === "run" || (row.runId != null && !row.session)) {
    if (row.machine || row.terminal?.includes("/")) {
      return { ok: false, message: "Cannot steer a run on another machine." };
    }
    const res = await execOrkFor(
      view,
      execFn,
      homeDir,
      ["run", "steer", String(row.runId), ...safeTrailingTextArg(text)],
      8000,
    );
    const note = cleanText(res?.stdout || res?.stderr || "", 240);
    if (res?.code !== 0) {
      return { ok: false, message: note || "Could not steer worker. Draft kept." };
    }
    return { ok: true, message: note || `Steered ${row.shortName}` };
  }

  let useMail = Boolean(mailOnly || !row.terminal);
  if (!useMail) {
    const res = await hcFn(["send", "--if", "idle", "--json", "--", row.terminal, text]);
    useMail = res?.code !== 0;
  }

  if (!useMail) {
    return { ok: true, message: `Sent to ${row.shortName}` };
  }

  const recipient = row.session || row.name || row.fullName;
  if (!recipient) {
    return { ok: false, message: "Agent busy. Open the session to respond." };
  }

  const res = await execOrkFor(
    view,
    execFn,
    homeDir,
    ["mail", "send", "--to", recipient, ...safeTrailingTextArg(text)],
    8000,
  );
  const receipt = cleanText(res?.stdout || "", 240);
  if (res?.code !== 0) {
    const errText = cleanText(res?.stderr || receipt || "Mailbox delivery failed. Draft kept.", 240);
    return { ok: false, message: errText };
  }
  return { ok: true, message: receipt || `Mailed to ${row.shortName}` };
}

export function followWorkerRun(view, { runFn, homeDir }, row, folder = "") {
  if (row?.machine || row?.terminal?.includes("/") || row?.runId == null) return false;
  const orkBin = resolveOrkBin(view, homeDir);
  const targetFolder = row.cwd || folder || undefined;
  runFn("terminal.open", {
    argv: [orkBin, "run", "follow", String(row.runId)],
    ...(targetFolder ? { folder: targetFolder } : {}),
    place: "tab",
  });
  return true;
}

export function launchHarnessTab(
  runFn,
  { spaceId = "", folder = "", harness = "claude-code", model = "", effort = "", prompt = "" } = {},
) {
  const argv = buildLaunchArgv(harness, { model, effort, prompt });
  const args = { argv };
  if (spaceId) args.space = spaceId;
  if (folder) args.folder = folder;
  runFn("tab.new", args);
  return argv;
}

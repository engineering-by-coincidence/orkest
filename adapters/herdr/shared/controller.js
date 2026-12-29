// Shared `ork` CLI transport, coalesced polling, quota cadence, balances, messaging, and launches.
// Takes Herdr hooks as parameters or uses `herdr` only through callers so Node tests can stub it.

import { buildLaunchArgv, cleanText, isRemoteTerminal } from "./identity.js";
import { buildTelemetrySnapshot } from "./model.js";
import { orkCandidates } from "./ork-bin.js";
import {
  API_WALLETS,
  latestBalance,
  newestAccountReadMs,
  normalizeApiUsage,
  normalizeQuotaAccounts,
  parseBalanceReading,
} from "./quota.js";
import { activeUsage } from "./quota-live.js";

export const STATUS_READ = Object.freeze(["status", "--json"]);
export const QUOTA_CACHED_READ = Object.freeze(["quota", "--json", "--cached"]);
export const QUOTA_AUTO_READ = Object.freeze(["quota", "--json"]);
export const QUOTA_REFRESH_READ = Object.freeze(["quota", "--json", "--refresh"]);
export const BALANCE_KEY_PREFIX = "ork.balance.";
export const QUOTA_TTL_MS = 45_000;
export const QUOTA_TIMEOUT_MS = 45_000;
export const POLL_MS = 5000;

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

function findPathToBlock(node, targetId, modName, role) {
  if (!node || typeof node !== "object") return null;
  if (
    (targetId && node.id === targetId) ||
    (role && node.content?.mod === modName && node.content?.props?.role === role)
  ) {
    return [node];
  }
  for (const child of Array.isArray(node.children) ? node.children : []) {
    const subPath = findPathToBlock(child, targetId, modName, role);
    if (subPath) return [node, ...subPath];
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
  modName = "ork",
  blockId = "",
  isBare = false,
  overlayId = "",
  root = null,
  panesList = [],
  spacesList = [],
  windowInfo = null,
} = {}) {
  if (windowInfo?.visible === false) return false;
  if (overlayId) return true;
  if (blockId) {
    const chain = findPathToBlock(root, blockId, modName, blockId);
    if (!chain) return true;
    for (let i = 0; i < chain.length; i++) {
      const node = chain[i];
      if (node.hidden === true) return false;
      if (typeof node.size?.px === "number" && node.size.px <= 0) return false;
      if (node.type === "stack" && chain[i + 1]) {
        const activeId = node.active ?? node.children?.[0]?.id;
        if (activeId && chain[i + 1].id !== activeId) return false;
      }
    }
    return true;
  }
  if (!isBare) {
    const modPanes = Array.isArray(panesList)
      ? panesList.filter((p) => p?.mod === modName)
      : [];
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
  if (layoutHasMod(root, modName)) return isModShownInLayout(root, modName);
  return !root || typeof root !== "object" || Object.keys(root).length === 0;
}

function isMutationArgs(args) {
  return (
    (args[0] === "mail" && args[1] === "send") ||
    (args[0] === "gate" && ["--pause", "--resume"].includes(args[1])) ||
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
  // Only within one copy of the mod: Herdr cancels the calls of a copy that is closed, and another
  // copy that waited for one of them would wait forever.
  const readFlights = (view.readFlights ??= new Map());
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

export function walletReadingFor(view, id) {
  const local = parseJsonSafe(localStorage.getItem(`${BALANCE_KEY_PREFIX}${id}`));
  const reading = latestBalance(local, view.externalBalances.get(id));
  return reading?.amount == null ? null : reading;
}

export async function refreshBalancesFor(view, { readTextFileFn, appHomeDir }) {
  for (const { id } of API_WALLETS) {
    let raw;
    try {
      raw = await readTextFileFn(`${appHomeDir}/data/ork/balance-${id}.json`);
    } catch {
      continue;
    }
    if (!raw) continue;
    view.externalBalances.set(id, parseJsonSafe(raw));
  }
}

export function saveBalanceFor(view, cx) {
  if (!view.editingWallet) return;
  const value = view.balanceInput.value().trim();
  const amount = parseBalanceReading(value, view.balanceCurrency);
  if (value && !amount) {
    view.setBanner(
      "Enter 25.00 in the selected currency, or leave blank to clear.",
      "blocked",
    );
    cx.notify();
    return;
  }
  const at = new Date().toISOString();
  localStorage.setItem(
    view.editingWallet,
    JSON.stringify({ amount, at, date: at.slice(0, 10) }),
  );
  view.editingWallet = null;
  view.focusHandle.focus();
  view.bannerText = "";
  cx.notify();
}

export function applyQuotaPayload(view, data, { fromCache = false } = {}) {
  view.quotaRaw = data;
  view.quotaAccounts = normalizeQuotaAccounts(data);
  view.apiUsage = normalizeApiUsage(data);
  view.quotaFailed = false;
  const newestReadMs = newestAccountReadMs(data);
  if (fromCache) {
    if (newestReadMs > 0) view.quotaFetchedAtMs = newestReadMs;
    if (!view.quotaUpdatedAt) {
      view.showingCache = newestReadMs > 0;
    } else if (newestReadMs > 0) {
      view.quotaUpdatedAt = usageStamp(newestReadMs);
    }
  } else {
    const at = Date.now();
    view.showingCache = false;
    view.quotaRetryAt = 0;
    view.quotaPolledAtMs = at;
    view.cacheChecked = at;
    view.quotaFetchedAtMs = newestReadMs;
    view.quotaUpdatedAt = newestReadMs > 0 ? usageStamp(newestReadMs) : "";
  }
}

export function markQuotaFailure(view) {
  view.quotaFailed = true;
  if (view.quotaRaw) view.quotaRaw = { ...view.quotaRaw, readFailed: true };
  view.quotaRetryAt = Date.now() + QUOTA_TTL_MS;
}

// spawn starts synchronously. Yield to GPUI before refreshAll requests a redraw.
export function refreshWhenShown(view, cx, visible) {
  const shown = view.isPanelShown();
  const resumed = visible && !view.wasWindowVisible;
  const opened = shown && !view.wasPanelShown && (view.coordination || view.isUsageOpen());
  view.wasWindowVisible = visible;
  view.wasPanelShown = shown;
  if (!resumed && !opened) return;
  cx.spawn(async (asyncCx) => {
    await asyncCx.sleep(1);
    if (view.isDisposed || !view.wasWindowVisible) return;
    view.pollBackoffStep = 0;
    view.pollChanged = false;
    await view.refreshAll(asyncCx);
  });
}

export function quotaRefreshPlan(
  view,
  { usageOpen, panelShown = true, forceQuota = false, manageQuota = true, now = Date.now() },
) {
  if (!manageQuota) {
    return { forceAllowed: false, shouldReadCache: false, shouldFetchQuota: false };
  }
  const forceAllowed = Boolean(forceQuota && panelShown);
  const quotaPolled = view.quotaPolledAtMs || 0;
  const shouldFetchQuota =
    forceAllowed ||
    (Boolean(usageOpen) &&
      now >= (view.quotaRetryAt || 0) &&
      (quotaPolled === 0 || now - quotaPolled >= QUOTA_TTL_MS));
  const shouldReadCache =
    (!view.cacheChecked && !view.quotaUpdatedAt) ||
    (Boolean(view.cacheChecked) &&
      now - view.cacheChecked >= QUOTA_TTL_MS &&
      !view.isFetchingQuota &&
      !shouldFetchQuota);
  return { forceAllowed, shouldReadCache, shouldFetchQuota };
}

export async function readCachedQuotaFor(view, hooks) {
  view.cacheChecked = Date.now();
  const data = await runCoalescedOrkJson(view, hooks, QUOTA_CACHED_READ, 7000);
  if (isQuotaSnapshot(data)) {
    applyQuotaPayload(view, data, { fromCache: true });
  } else if (view.quotaRaw === undefined) {
    view.quotaRaw = null;
  }
}

export function spawnQuotaRefreshFor(
  view,
  cx,
  hooks,
  { force = false, checkingFn, publishFn } = {},
) {
  const seq = (view.quotaReadSeq = (view.quotaReadSeq || 0) + 1);
  view.isFetchingQuota = true;
  view.quotaActive = (view.quotaActive || 0) + 1;
  const args = force ? QUOTA_REFRESH_READ : QUOTA_AUTO_READ;
  cx.spawn(async (quotaCx) => {
    try {
      const data = await runCoalescedOrkJson(view, hooks, args, QUOTA_TIMEOUT_MS);
      if (view.isDisposed || seq < (view.quotaAppliedSeq || 0)) return;
      view.quotaAppliedSeq = seq;
      if (isQuotaSnapshot(data)) {
        applyQuotaPayload(view, data, { fromCache: false });
      } else {
        markQuotaFailure(view);
      }
      if (!checkingFn?.() && !view.isDisposed) publishFn?.(view);
    } catch {
      if (!view.isDisposed && seq >= (view.quotaAppliedSeq || 0)) {
        view.quotaAppliedSeq = seq;
        markQuotaFailure(view);
        if (!checkingFn?.()) publishFn?.(view);
      }
    } finally {
      view.quotaActive = Math.max(0, (view.quotaActive || 1) - 1);
      view.isFetchingQuota = view.quotaActive > 0;
      if (!view.isDisposed) quotaCx.notify();
    }
  });
}

export function publishTelemetryFor(view, { setSharedFn, terminalsFn }) {
  const termList = terminalsFn();
  const snapshot = buildTelemetrySnapshot(view.statusData, view.quotaAccounts, termList, view.statusFailed);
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

export function sameSessionRow(a, b) {
  const sa = cleanText(a?.session || "", 128);
  const sb = cleanText(b?.session || "", 128);
  return Boolean(sa && sb && sa === sb);
}

export function resolveSelectedRow(view, inbox) {
  const direct = view.inboxSelection(inbox);
  if (direct) return direct;
  const saved = view.selectedRow;
  return Array.isArray(inbox?.rows) && inbox.rows.some((row) => sameSessionRow(row, saved))
    ? saved
    : null;
}

function terminalMatchesSession(term, chosenSession) {
  if (!term) return false;
  return cleanText(term.labels?.["ork.session"] || "", 128) === chosenSession;
}

function terminalMayBeIdle(term) {
  const labelState = cleanText(term?.labels?.["ork.state"] || "", 32).toLowerCase();
  if (labelState === "working" || labelState === "asking") return false;
  const status = cleanText(String(term?.status || ""), 32).toLowerCase();
  return !["working", "running", "busy", "active", "blocked", "asking", "waiting"].includes(status);
}

export async function deliverAgentMessage(
  view,
  { hcFn, execFn, homeDir, terminalsFn },
  row,
  rawText,
  { mailOnly = false } = {},
) {
  const text = String(rawText || "").trim();
  if (!row || !text) return { ok: false, message: "" };
  const isRemote = isRemoteTerminal(row);

  if (row.kind === "run" || (row.runId != null && !row.session)) {
    if (isRemote) return { ok: false, message: "Cannot steer a run on another machine." };
    const args = ["run", "steer", String(row.runId), ...safeTrailingTextArg(text)];
    let res;
    try {
      res = await execOrkFor(view, execFn, homeDir, args, 15_000);
    } catch {
      return { ok: false, message: "No answer from ork; it may or may not arrive. Draft kept." };
    }
    const note = cleanText(res?.stdout || res?.stderr || "", 240);
    if (res?.code !== 0) return { ok: false, message: note || "Could not steer worker. Draft kept." };
    return { ok: true, message: note || `Steered ${row.shortName}` };
  }

  const chosenSession = cleanText(row.session || "", 128);
  let sessionMismatch = false;
  let useMail = !isRemote && Boolean(mailOnly || !row.terminal);
  if (!useMail) {
    if (!row.terminal) return { ok: false, message: "Agent busy. Open the session to respond." };
    const termList = typeof terminalsFn === "function" ? terminalsFn() : null;
    if (!Array.isArray(termList)) return { ok: false, message: "Terminal list unavailable. Draft kept." };
    const term = termList.find((item) => item?.address === row.terminal) || null;
    if (!terminalMatchesSession(term, chosenSession)) {
      sessionMismatch = true;
      useMail = true;
    } else if (!terminalMayBeIdle(term)) {
      useMail = true;
    } else {
      const isDone = cleanText(String(term.status || ""), 32).toLowerCase() === "done";
      const sendArgs = isDone
        ? ["send", "--json", "--", row.terminal, text]
        : ["send", "--if", "idle", "--json", "--", row.terminal, text];
      useMail = (await hcFn(sendArgs))?.code !== 0;
    }
  }

  if (!useMail) return { ok: true, message: `Sent to ${row.shortName}` };
  if (isRemote) {
    const message = sessionMismatch
      ? "Session changed in that terminal. Open the session to respond."
      : "Agent busy. Open the session to respond.";
    return { ok: false, message };
  }
  const recipient = row.session || row.name || row.fullName;
  if (!recipient) return { ok: false, message: "Agent busy. Open the session to respond." };
  const mailArgs = ["mail", "send", "--to", recipient, ...safeTrailingTextArg(text)];
  const res = await execOrkFor(view, execFn, homeDir, mailArgs, 8000);
  const receipt = cleanText(res?.stdout || "", 240);
  if (res?.code !== 0) {
    const fallback = "Mail delivery failed. Draft kept.";
    const errText = cleanText(res?.stderr || receipt || fallback, 240);
    return { ok: false, message: errText };
  }
  return { ok: true, message: receipt || `Mailed to ${row.shortName}` };
}

export function followWorkerRun(view, { runFn, homeDir }, row, folder = "") {
  if (isRemoteTerminal(row) || row?.runId == null) return false;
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

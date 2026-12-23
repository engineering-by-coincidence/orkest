// Polling, quota refresh, wallet balances, screen preview, messaging, launch, and keyboard handlers.

import {
  appHome,
  checking,
  closeOverlay,
  exec,
  hc,
  home,
  notify,
  readTextFile,
  run,
  setBadge,
  setShared,
  spaces,
  terminalRows,
  terminals,
} from "herdr";

import {
  deliverAgentMessage,
  isQuotaSnapshot,
  launchHarnessTab,
  parseJsonSafe,
  publishTelemetryFor,
  QUOTA_AUTO_READ,
  QUOTA_CACHED_READ,
  QUOTA_REFRESH_READ,
  QUOTA_TIMEOUT_MS,
  QUOTA_TTL_MS,
  runCoalescedOrkJson,
  STATUS_READ,
  usageStamp,
} from "./shared/controller.js";
import {
  detectNotificationTransitions,
  extractSessionsFromStatus,
  formatTerminalRows,
  summarizeCounts,
} from "./shared/model.js";
import {
  API_WALLETS,
  newestAccountReadMs,
  normalizeApiUsage,
  normalizeQuotaAccounts,
  parseBalanceReading,
} from "./shared/quota.js";

export function readOrkJson(view, args, timeout = 7000) {
  return runCoalescedOrkJson(
    view,
    { execFn: exec, homeDir: home(), appHomeDir: appHome() },
    args,
    timeout,
  );
}

export function publishOrkTelemetry(view) {
  publishTelemetryFor(view, { setSharedFn: setShared, terminalsFn: terminals });
}

export async function refreshBalancesForView(view) {
  for (const { id } of API_WALLETS) {
    let raw;
    try {
      raw = await readTextFile(`${appHome()}/data/ork/balance-${id}.json`);
    } catch {
      continue;
    }
    if (!raw) continue;
    view.externalBalances.set(id, parseJsonSafe(raw));
  }
}

export function saveBalanceForView(view, cx) {
  if (!view.editingWallet) return;
  const value = view.balanceInput.value().trim();
  const amount = parseBalanceReading(value, view.balanceCurrency);
  if (value && !amount) {
    view.setBanner("Enter 25.00 in the selected currency, or leave blank to clear.", "blocked");
    cx.notify();
    return;
  }
  const at = new Date().toISOString();
  localStorage.setItem(view.editingWallet, JSON.stringify({ amount, at, date: at.slice(0, 10) }));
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

function markQuotaFailure(view) {
  view.quotaFailed = true;
  if (view.quotaRaw) view.quotaRaw = { ...view.quotaRaw, readFailed: true };
  view.quotaRetryAt = Date.now() + QUOTA_TTL_MS;
}

export async function readCachedQuota(view) {
  view.cacheChecked = Date.now();
  const data = await readOrkJson(view, QUOTA_CACHED_READ, 7000);
  if (isQuotaSnapshot(data)) {
    applyQuotaPayload(view, data, { fromCache: true });
  } else if (view.quotaRaw === undefined) {
    view.quotaRaw = null;
  }
}

export function spawnQuotaRefresh(view, cx, { force = false } = {}) {
  const seq = (view.quotaReadSeq = (view.quotaReadSeq || 0) + 1);
  view.isFetchingQuota = true;
  view.quotaActive = (view.quotaActive || 0) + 1;
  const args = force ? QUOTA_REFRESH_READ : QUOTA_AUTO_READ;
  cx.spawn(async (quotaCx) => {
    try {
      const data = await readOrkJson(view, args, QUOTA_TIMEOUT_MS);
      if (view.isDisposed || seq < (view.quotaAppliedSeq || 0)) return;
      view.quotaAppliedSeq = seq;
      if (isQuotaSnapshot(data)) {
        applyQuotaPayload(view, data, { fromCache: false });
      } else {
        markQuotaFailure(view);
      }
      if (!checking() && !view.isDisposed) publishOrkTelemetry(view);
    } catch {
      if (!view.isDisposed && seq >= (view.quotaAppliedSeq || 0)) {
        view.quotaAppliedSeq = seq;
        markQuotaFailure(view);
        if (!checking()) publishOrkTelemetry(view);
      }
    } finally {
      view.quotaActive = Math.max(0, (view.quotaActive || 1) - 1);
      view.isFetchingQuota = view.quotaActive > 0;
      if (!view.isDisposed) quotaCx.notify();
    }
  });
}

export async function refreshAllForView(view, cx, { forceQuota = false } = {}) {
  if (view.isDisposed) return;
  if (view.isRefreshing) {
    if (forceQuota) view.pendingForceQuota = true;
    return;
  }
  const nowStarted = Date.now();
  view.isRefreshing = true;
  if (forceQuota) {
    view.pollBackoffStep = 0;
    view.pollChanged = false;
  }
  cx.notify();
  try {
    const panelShown = view.isPanelShown ? view.isPanelShown() : true;
    const usageOpen = view.isUsageOpen ? view.isUsageOpen() : view.mode === "usage";
    const forceAllowed = Boolean(forceQuota && panelShown);
    if (usageOpen) await refreshBalancesForView(view);
    if (view.isDisposed) return;

    const now = Date.now();
    const quotaPolled = view.quotaPolledAtMs || 0;
    const shouldFetchQuota =
      forceAllowed ||
      (usageOpen &&
        now >= (view.quotaRetryAt || 0) &&
        (quotaPolled === 0 || now - quotaPolled >= QUOTA_TTL_MS));

    if (
      (!view.cacheChecked && !view.quotaUpdatedAt) ||
      (view.cacheChecked &&
        now - view.cacheChecked >= QUOTA_TTL_MS &&
        !view.isFetchingQuota &&
        !shouldFetchQuota)
    ) {
      await readCachedQuota(view);
      if (!view.isDisposed) cx.notify();
    }
    if (view.isDisposed) return;

    const statusData = await readOrkJson(view, STATUS_READ, 7000);
    view.statusFailed = !statusData || typeof statusData !== "object";
    if (!view.statusFailed) {
      view.statusData = statusData;
      view.peers = extractSessionsFromStatus(statusData);
    }

    if (!checking()) publishOrkTelemetry(view);
    if (shouldFetchQuota && (forceAllowed || !view.isFetchingQuota)) {
      spawnQuotaRefresh(view, cx, { force: forceAllowed });
    }

    const { rows } = view.directory(true);
    const activityKey = JSON.stringify(
      rows.map((row) => [
        row.terminal,
        row.session,
        row.runId,
        row.status,
        row.activity,
        row.attention,
        row.task,
        row.current,
      ]),
    );
    const isChanged = activityKey !== view.lastActivityKey;
    view.lastActivityKey = activityKey;
    view.lastRows = rows;
    view.pollChanged = isChanged;
    const counts = summarizeCounts(rows);
    const hasActive = counts.working > 0 || counts.blocked > 0;
    if (isChanged || hasActive || usageOpen || forceAllowed) {
      view.pollBackoffStep = 0;
    } else {
      view.pollBackoffStep = Math.min(4, (view.pollBackoffStep || 0) + 1);
    }

    const { nextMap, notifications } = detectNotificationTransitions(view.lastStatusMap, rows);
    view.lastStatusMap = nextMap;
    const nativeAgents = new Set(
      terminals()
        .filter((term) => term.status)
        .map((term) => term.address),
    );
    for (const note of notifications) {
      if (nativeAgents.has(note.terminal)) continue;
      notify({
        title: note.title,
        body: note.body,
        level: note.level,
        ...(note.terminal && {
          action: { name: "agent.focus", args: { terminal: note.terminal } },
        }),
      });
    }

    const nextBadge = counts.blocked > 0 ? String(counts.blocked) : null;
    if (nextBadge !== view.lastBadge) {
      view.lastBadge = nextBadge;
      setBadge(nextBadge);
    }

    if (view.showScreen) await refreshSelectedScreenForView(view, cx);
  } finally {
    view.nextPollAt = nowStarted + view.pollDelayMs();
    view.isRefreshing = false;
    cx.notify();
    if (!view.isDisposed && view.pendingForceQuota) {
      view.pendingForceQuota = false;
      cx.spawn(async (forceCx) => refreshAllForView(view, forceCx, { forceQuota: true }));
    }
  }
}

export async function refreshSelectedScreenForView(view, cx) {
  const row = view.inboxSelection(view.inbox());
  if (!row?.terminal || !view.showScreen || view.screenLoading) return;
  const request = ++view.screenRequest;
  view.screenTerminal = row.terminal;
  view.screenLoading = true;
  cx.notify();
  try {
    let direct = terminalRows(row.terminal, 0, 128);
    if (direct?.total > 128) direct = terminalRows(row.terminal, direct.total - 128, 128);
    const result = direct ? null : await hc(["read", "--lines", "40", row.terminal]);
    if (request !== view.screenRequest || view.isDisposed) return;
    if (!direct && result?.code !== 0) throw new Error("Read failed");
    const output = result?.stdout?.trimEnd();
    view.screenLines = output ? output.split("\n").slice(-24) : formatTerminalRows(direct, 24);
    view.screenError = false;
  } catch {
    if (request !== view.screenRequest || view.isDisposed) return;
    view.screenLines = [];
    view.screenError = true;
  } finally {
    if (request === view.screenRequest && !view.isDisposed) {
      view.screenLoading = false;
      cx.notify();
    }
  }
}

export function sendAgentMessageForView(view, cx) {
  const row = view.inboxSelection(view.inbox());
  const text = view.inboxInput.value().trim();
  if (text.length > 2000) {
    view.setBanner("Message exceeds 2,000 characters", "blocked");
    cx.notify();
    return;
  }
  if (!row || !text || view.isSending) return;
  view.isSending = true;
  cx.notify();
  cx.spawn(async (asyncCx) => {
    try {
      const res = await deliverAgentMessage(
        view,
        { hcFn: hc, execFn: exec, homeDir: home() },
        row,
        text,
        { mailOnly: view.mailOnly },
      );
      view.setBanner(res.message, res.ok ? "done" : "blocked");
      if (res.ok) {
        if (view.drafts?.get(row.key)?.text.trim() === text) view.drafts.delete(row.key);
        if (view.inboxKey === row.key && view.inboxInput.value().trim() === text) {
          view.inboxInput.set_value("");
          view.composing = false;
          view.focusHandle?.focus();
        }
      }
    } catch {
      view.setBanner(`Couldn't reach ${row.shortName}`, "blocked");
    } finally {
      view.isSending = false;
      asyncCx.notify();
    }
  });
}

export function spawnNewAgentForView(view, cx) {
  const prompt = view.missionInput.value().trim();
  if (prompt.length > 2000) {
    view.setBanner("Prompt exceeds 2,000 characters", "blocked");
    cx.notify();
    return;
  }
  const target = spaces().find((space) => space.id === view.launchId) || null;
  const folder = view.launchDirInput.value().trim() || target?.folder || "";
  if (!folder && !target) return;
  launchHarnessTab(run, {
    spaceId: target?.id || "",
    folder,
    harness: view.launchHarness,
    model: view.launchModelInput.value().trim(),
    effort: view.launchEffort,
    prompt,
  });
  view.setBanner("Started in " + (target?.name || folder), "done");
  view.missionInput.set_value("");
  view.showMission = false;
  view.menu = "";
  view.focusHandle?.focus?.();
  view.refreshSoon(cx);
}

export function handleOrkKeyDown(view, event, cx) {
  const key = event?.key || "";
  if (
    key === "escape" &&
    view.mode !== "usage" &&
    (view.menu || view.composing || view.moreActions || view.showMission) &&
    !view.editingWallet
  ) {
    cx.stop_propagation();
    if (view.menu) view.menu = "";
    else if (view.moreActions) view.moreActions = false;
    else if (view.composing) view.composing = false;
    else view.showMission = false;
    view.focusHandle.focus();
    cx.notify();
    return;
  }
  const atRoot = view.focusHandle.is_focused();
  const atDrawer = view.drawerFocus?.is_focused();
  if (key === "escape" && !atRoot && (!atDrawer || view.editingWallet)) {
    cx.stop_propagation();
    if (view.mode === "usage") {
      view.editingWallet = null;
      view.drawerFocus.focus();
    } else {
      view.focusHandle.focus();
    }
    cx.notify();
    return;
  }
  if (!atRoot && !atDrawer) return;
  if (key === "4" || (key === "escape" && view.mode === "usage" && !view.editingWallet)) {
    cx.stop_propagation();
    view.toggleUsage(view.mode !== "usage", cx);
    return;
  }
  if (atDrawer && (key === "enter" || key === "space")) return;
  const shortcut = { 1: "agents", 2: "new-agent", 3: "peers", 5: "inbox" }[key];
  if (shortcut) {
    view.navigate(shortcut);
    view.focusHandle.focus();
    cx.notify();
    return;
  }
  if (key === "r") {
    view.refreshSoon(cx, {
      forceQuota: view.isUsageOpen ? view.isUsageOpen() : view.mode === "usage",
    });
    return;
  }
  if (key === "escape") {
    if (view.editingWallet) {
      view.editingWallet = null;
      cx.notify();
    } else if (view.showScreen) {
      view.toggleScreen(cx);
      cx.notify();
    } else if (view.overlayId) {
      closeOverlay(view.overlayId);
    }
    return;
  }
  const inbox = view.inbox();
  const rows = inbox.visible;
  if (rows.length === 0) return;
  const currentIdx = view.inboxKey
    ? rows.findIndex((r) => r.key === view.inboxKey)
    : rows.findIndex((r) => r.current);
  if (key === "down" || key === "j") {
    view.selectAgent(rows[(currentIdx + 1) % rows.length]);
    view.revealSelection(inbox);
    cx.notify();
  } else if (key === "up" || key === "k") {
    view.selectAgent(
      rows[(currentIdx === -1 ? rows.length - 1 : currentIdx - 1 + rows.length) % rows.length],
    );
    view.revealSelection(inbox);
    cx.notify();
  } else if (key === "space" && rows[currentIdx]) {
    cx.stop_propagation();
    view.selectAgent(view.inboxKey ? null : rows[currentIdx]);
    cx.notify();
  } else if (key === "enter" && rows[currentIdx]?.terminal) {
    view.focusSession(rows[currentIdx].terminal);
  } else if (key === "p") {
    view.openPeek(rows[currentIdx], cx);
  } else if (key === "s" && rows[currentIdx]?.terminal) {
    if (!view.inboxKey) view.selectAgent(rows[currentIdx]);
    view.toggleScreen(cx);
  }
}

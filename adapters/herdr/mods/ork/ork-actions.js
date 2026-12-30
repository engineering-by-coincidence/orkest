// Polling, quota refresh, wallet balances, and screen preview.

import {
  appHome,
  checking,
  exec,
  hc,
  home,
  layout,
  notify,
  readTextFile,
  setBadge,
  setShared,
  terminalRows,
  terminals,
} from "herdr";

import { hasUsageDock } from "./shared/block-visibility.js";
import {
  applyQuotaPayload,
  publishTelemetryFor,
  quotaRefreshPlan,
  readCachedQuotaFor,
  refreshBalancesFor,
  runCoalescedOrkJson,
  saveBalanceFor,
  spawnQuotaRefreshFor,
  STATUS_READ,
} from "./shared/controller.js";
import {
  detectNotificationTransitions,
  extractSessionsFromStatus,
  formatTerminalRows,
  summarizeCounts,
} from "./shared/model.js";
function orkHooks() {
  return { execFn: exec, homeDir: home(), appHomeDir: appHome() };
}

export function readOrkJson(view, args, timeout = 7000) {
  return runCoalescedOrkJson(view, orkHooks(), args, timeout);
}

export function publishOrkTelemetry(view) {
  if (!hasUsageDock(layout())) publishTelemetryFor(view, { setSharedFn: setShared, terminalsFn: terminals });
}

export function refreshBalancesForView(view) {
  return refreshBalancesFor(view, { readTextFileFn: readTextFile, appHomeDir: appHome() });
}

export function saveBalanceForView(view, cx) {
  saveBalanceFor(view, cx);
}

export { applyQuotaPayload };

export function readCachedQuota(view) {
  return readCachedQuotaFor(view, orkHooks());
}

export function spawnQuotaRefresh(view, cx, { force = false } = {}) {
  spawnQuotaRefreshFor(view, cx, orkHooks(), {
    force,
    checkingFn: checking,
    publishFn: publishOrkTelemetry,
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
  try {
    cx.notify();
    const panelShown = view.isPanelShown ? view.isPanelShown() : true;
    const usageOpen = view.isUsageOpen ? view.isUsageOpen() : view.mode === "usage";
    if (usageOpen) await refreshBalancesForView(view);
    if (view.isDisposed) return;

    const { forceAllowed, shouldReadCache, shouldFetchQuota } = quotaRefreshPlan(view, {
      usageOpen,
      panelShown,
      manageQuota: !hasUsageDock(layout()),
      forceQuota,
    });
    if (shouldReadCache) {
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
    view.isRefreshing = false;
    view.nextPollAt = nowStarted + view.pollDelayMs();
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

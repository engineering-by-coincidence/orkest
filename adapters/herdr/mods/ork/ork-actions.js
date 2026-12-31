// Polling, quota refresh, wallet balances, and screen preview.

import {
  appHome,
  checking,
  exec,
  home,
  layout,
  readTextFile,
  setShared,
  terminals,
} from "herdr";

import { hasUsageDock } from "./shared/block-visibility.js";
import { noteChanges } from "./shared/changes.js";
import { refreshSelectedScreen } from "./shared/selected-screen.js";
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
import { extractSessionsFromStatus } from "./shared/model.js";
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

    noteChanges(view, usageOpen || forceAllowed);
    if (view.showScreen) await refreshSelectedScreen(view, cx);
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

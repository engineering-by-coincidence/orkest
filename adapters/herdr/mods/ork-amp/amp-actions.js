// Polling, quota cadence, telemetry merging (panel + usage-dock), and screen reading for `ork-amp`.

import { hasUsageDock } from "./shared/block-visibility.js";
import { noteChanges } from "./shared/changes.js";
import { refreshSelectedScreen } from "./shared/selected-screen.js";
import {
  appHome,
  checking,
  exec,
  home,
  layout,
  readTextFile,
  setShared,
  shared,
  terminals,
} from "herdr";

import { AMP_USAGE_DOCK_OPEN_KEY } from "./shared/amp-palette.js";
import {
  applyQuotaPayload,
  quotaRefreshPlan,
  readCachedQuotaFor,
  refreshBalancesFor,
  runCoalescedOrkJson,
  saveBalanceFor,
  spawnQuotaRefreshFor,
  STATUS_READ,
} from "./shared/controller.js";
import { buildTelemetrySnapshot, extractSessionsFromStatus } from "./shared/model.js";
import { activeUsage } from "./shared/quota-live.js";

export { applyAmpCommand } from "./amp-commands.js";

function ampHooks() {
  return { execFn: exec, homeDir: home(), appHomeDir: appHome() };
}

export function isAmpUsageOpen(view) {
  if (view.isUsageOpen) return view.isUsageOpen();
  if (view.isUsageDock) {
    return Boolean(shared(AMP_USAGE_DOCK_OPEN_KEY)) || view.deckHeight >= 90;
  }
  return view.mode === "usage";
}

export function readAmpOrkJson(view, args, timeout = 7000) {
  return runCoalescedOrkJson(view, ampHooks(), args, timeout);
}

export function publishAmpTelemetry(view) {
  const prev = shared("ork.telemetry");
  const base = prev && typeof prev === "object" ? { ...prev } : {};
  const termList = terminals();
  const snapshot = buildTelemetrySnapshot(view.statusData, view.quotaAccounts, termList, view.statusFailed);
  const hasDockedUsage = hasUsageDock(layout());
  const quotaSource = view.quotaRaw === undefined ? undefined : view.quotaRaw;
  const terminalReadings = (statusSource) =>
    Object.fromEntries(
      termList.map((term) => [term.address, activeUsage(term, quotaSource, statusSource)]),
    );

  let merged;
  if (view.isUsageDock) {
    const nextByTerminal =
      view.quotaRaw !== undefined
        ? terminalReadings(base.statusData ?? view.statusData)
        : base.byTerminal;
    merged = {
      ...base,
      quotaAccounts: view.quotaAccounts,
      fuelStrip: snapshot.fuelStrip,
      quotaByHarness: snapshot.quotaByHarness,
      quotaFailed: Boolean(view.quotaFailed),
      ...(nextByTerminal ? { byTerminal: nextByTerminal } : {}),
    };
  } else if (hasDockedUsage) {
    merged = {
      ...snapshot,
      statusData: view.statusData,
      quotaAccounts: base.quotaAccounts ?? view.quotaAccounts,
      fuelStrip: base.fuelStrip ?? snapshot.fuelStrip,
      quotaByHarness: base.quotaByHarness ?? snapshot.quotaByHarness,
      quotaFailed: base.quotaFailed ?? Boolean(view.quotaFailed),
      byTerminal: base.byTerminal ?? terminalReadings(view.statusData),
    };
  } else {
    merged = {
      ...snapshot,
      statusData: view.statusData,
      quotaAccounts: view.quotaAccounts,
      quotaFailed: Boolean(view.quotaFailed),
      byTerminal: terminalReadings(view.statusData),
    };
  }

  const serialized = JSON.stringify(merged);
  if (serialized === view.lastTelemetryJson) return;
  view.lastTelemetryJson = serialized;
  setShared("ork.telemetry", merged);
}

export { applyQuotaPayload as applyAmpQuotaPayload };

export function readAmpCachedQuota(view) {
  return readCachedQuotaFor(view, ampHooks());
}

export function spawnAmpQuotaRefresh(view, cx, { force = false } = {}) {
  spawnQuotaRefreshFor(view, cx, ampHooks(), {
    force,
    checkingFn: checking,
    publishFn: publishAmpTelemetry,
  });
}

export function refreshBalancesForView(view) {
  return refreshBalancesFor(view, { readTextFileFn: readTextFile, appHomeDir: appHome() });
}

export function saveBalanceForView(view, cx) {
  saveBalanceFor(view, cx);
}

export async function refreshAllForAmpView(view, cx, { forceQuota = false } = {}) {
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
    const dockOwnsQuota =
      !view.isUsageDock && hasUsageDock(layout());
    const shouldManageQuota = view.isUsageDock || !dockOwnsQuota;
    const panelShown = view.isPanelShown ? view.isPanelShown() : true;
    const usageOpen = isAmpUsageOpen(view);
    const drawerOpen = view.isUsageDrawerOpen ? view.isUsageDrawerOpen() : usageOpen;

    if (shouldManageQuota && drawerOpen) {
      await refreshBalancesForView(view);
    }
    if (view.isDisposed) return;

    const { forceAllowed, shouldReadCache, shouldFetchQuota } = quotaRefreshPlan(view, {
      usageOpen,
      panelShown,
      forceQuota,
      manageQuota: shouldManageQuota,
    });
    if (shouldReadCache) {
      await readAmpCachedQuota(view);
      if (!view.isDisposed) cx.notify();
    }
    if (view.isDisposed) return;

    if (!view.isUsageDock) {
      const statusData = await readAmpOrkJson(view, STATUS_READ, 7000);
      view.statusFailed = !statusData || typeof statusData !== "object";
      if (!view.statusFailed) {
        view.statusData = statusData;
        view.peers = extractSessionsFromStatus(statusData);
      }
    }

    if (!checking()) publishAmpTelemetry(view);

    if (shouldFetchQuota && (forceAllowed || !view.isFetchingQuota)) {
      spawnAmpQuotaRefresh(view, cx, { force: forceAllowed });
    }

    if (view.isUsageDock) {
      view.pollBackoffStep = 0;
      return;
    }

    noteChanges(view, usageOpen || forceAllowed);
    if (view.showScreen) await refreshSelectedScreen(view, cx);
  } finally {
    view.isRefreshing = false;
    view.nextPollAt = nowStarted + view.pollDelayMs();
    cx.notify();
    if (!view.isDisposed && view.pendingForceQuota) {
      view.pendingForceQuota = false;
      cx.spawn(async (forceCx) => refreshAllForAmpView(view, forceCx, { forceQuota: true }));
    }
  }
}

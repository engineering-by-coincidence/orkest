// Polling, quota cadence, telemetry merging (panel + usage-dock), and screen reading for `ork-amp`.

import {
  appHome,
  checking,
  exec,
  hc,
  home,
  notify,
  readTextFile,
  setBadge,
  setShared,
  shared,
  terminalRows,
  terminals,
} from "herdr";

import { AMP_USAGE_DOCK_KEY, AMP_USAGE_DOCK_OPEN_KEY } from "./shared/amp-palette.js";
import {
  applyQuotaPayload,
  quotaRefreshPlan,
  readCachedQuotaFor,
  refreshBalancesFor,
  runCoalescedOrkJson,
  saveBalanceFor,
  spawnQuotaRefreshFor,
  STATUS_READ,
  walletReadingFor,
} from "./shared/controller.js";
import {
  buildTelemetrySnapshot,
  detectNotificationTransitions,
  extractSessionsFromStatus,
  formatTerminalRows,
  summarizeCounts,
} from "./shared/model.js";
import { activeUsage } from "./shared/quota-live.js";

export {
  applyAmpCommand,
  handleAmpKeyDown,
  sendAmpAgentMessage,
  spawnAmpNewAgent,
} from "./amp-commands.js";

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
  const snapshot = buildTelemetrySnapshot(view.statusData, view.quotaAccounts, termList);
  const hasDockedUsage = Boolean(shared(AMP_USAGE_DOCK_KEY)) && !view.overlayId;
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

export function walletReadingForView(view, id) {
  return walletReadingFor(view, id);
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
      Boolean(shared(AMP_USAGE_DOCK_KEY)) && !view.isUsageDock && !view.overlayId;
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

    if (view.showScreen) await refreshSelectedScreenForAmpView(view, cx);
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

export async function refreshSelectedScreenForAmpView(view, cx) {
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

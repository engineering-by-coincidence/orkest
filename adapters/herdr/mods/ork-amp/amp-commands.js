// Messaging, worker steer, direct harness launch, command routing, and keyboard navigation for `ork-amp`.

import { closeOverlay, exec, hc, home, run, shared, spaces, terminals } from "herdr";

import { isAmpUsageOpen } from "./amp-actions.js";
import { AMP_USAGE_DOCK_KEY, AMP_USAGE_DOCK_OPEN_KEY } from "./shared/amp-palette.js";
import { deliverAgentMessage, launchHarnessTab, resolveSelectedRow } from "./shared/controller.js";

export function sendAmpAgentMessage(view, cx) {
  const row = resolveSelectedRow(view, view.inbox());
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
        { hcFn: hc, execFn: exec, homeDir: home(), terminalsFn: terminals },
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

export function spawnAmpNewAgent(view, cx) {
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

export async function applyAmpCommand(view, command, asyncCx) {
  if (view.isUsageDock) {
    if (command === "usage" || command === "quota") {
      const next = !(Boolean(shared(AMP_USAGE_DOCK_OPEN_KEY)) || view.deckHeight >= 90);
      view.toggleUsageDock(next, asyncCx);
      return;
    }
    if (command === "refresh") {
      await view.refreshAll(asyncCx, { forceQuota: isAmpUsageOpen(view) });
    }
    return;
  }
  if (command === "focus") {
    view.focusHandle?.focus?.();
    return;
  }
  if (["agents", "inbox", "peers"].includes(command)) {
    view.navigate(command);
    view.focusHandle?.focus?.();
    asyncCx.notify();
    view.pollBackoffStep = 0;
    view.pollChanged = false;
    await view.refreshAll(asyncCx);
    return;
  }
  if (command === "usage" || command === "quota") {
    if (Boolean(shared(AMP_USAGE_DOCK_KEY)) && !view.overlayId) return;
    view.navigate(command);
    view.focusHandle?.focus?.();
    asyncCx.notify();
    view.pollBackoffStep = 0;
    view.pollChanged = false;
    await view.refreshAll(asyncCx);
    return;
  }
  if (command === "window") {
    view.openFloatingDesk();
    return;
  }
  if (command === "refresh") {
    view.pollBackoffStep = 0;
    view.pollChanged = false;
    await view.refreshAll(asyncCx, { forceQuota: isAmpUsageOpen(view) });
  }
}

export function handleAmpKeyDown(view, event, cx) {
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
    } else view.focusHandle.focus();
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
    view.refreshSoon(cx, { forceQuota: isAmpUsageOpen(view) });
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

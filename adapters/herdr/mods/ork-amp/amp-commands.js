// Usage dock and desktop command routing for the AMP desk.
import { shared } from "herdr";
import { isAmpUsageOpen } from "./amp-actions.js";
import { AMP_USAGE_DOCK_KEY, AMP_USAGE_DOCK_OPEN_KEY } from "./shared/amp-palette.js";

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

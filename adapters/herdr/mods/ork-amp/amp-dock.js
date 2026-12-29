// Bottom horizontal Winamp VFD `role: "usage-dock"` rack and animated `QUOTA MONITOR` drawer for `ork-amp`.
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { h_flex, Toggle, v_flex } from "gpui-base";
import { Background, div, PathBuilder } from "gpui-kit";
import { run, setShared, settings, shared } from "herdr";

import {
  renderDockEmptyBay,
  renderDockPoolCell,
  renderDockUnavailableBay,
} from "./amp-dock-cells.js";
import { renderQuota } from "./amp-usage.js";
import { ampPal, ampTokens, monoFontFamily, TYPE } from "./amp-widgets.js";
import { AMP_USAGE_DOCK_OPEN_KEY } from "./shared/amp-palette.js";
import { ampBrushedBg, ampExtrudedBevel, ampPaintPath } from "./shared/amp-ui.js";
import { QUOTA_TTL_MS } from "./shared/controller.js";

const DECK_TRI_UP = PathBuilder.fill().move_to("50%", "10%").line_to("94%", "92%")
  .line_to("6%", "92%").close().build();

const DECK_TRI_DOWN = PathBuilder.fill().move_to("6%", "8%").line_to("94%", "8%")
  .line_to("50%", "90%").close().build();

export function toggleUsageDockForView(view, open, cx) {
  const tk = ampTokens();
  const motion = tk.motion || { fast: 140, normal: 200 };
  const next = Boolean(open);
  const dockH = tk.header.usageDockHeight;
  const expandedH = tk.header.usageDockExpandedHeight;
  const targetPx = next ? expandedH : dockH;

  view.dockAnimTimer?.cancel?.();
  view.dockAnimTimer = null;
  setShared(AMP_USAGE_DOCK_OPEN_KEY, next);
  if (next && view.isUsageDock && view.isPanelShown?.() !== false) {
    const now = Date.now();
    if (!view.quotaPolledAtMs || view.quotaFailed || now - view.quotaPolledAtMs >= QUOTA_TTL_MS) {
      view.refreshSoon(cx, { forceQuota: false });
    }
  }

  if (view.reduceMotion || !cx?.timer) {
    view.dockAnimPx = targetPx;
    view.dockAnimating = false;
    view.dockPanelOpen = next;
    run("layout.resize", { id: "usage-dock", px: targetPx });
    cx?.notify?.();
    return;
  }

  if (next) {
    view.dockAnimating = true;
    view.dockPanelOpen = false;
    view.dockAnimPx = expandedH;
    run("layout.resize", { id: "usage-dock", px: expandedH });
    cx?.notify?.();
    view.dockAnimTimer = cx.timer.after(16, (timerCx) => {
      if (view.isDisposed) return;
      view.dockPanelOpen = true;
      view.dockAnimating = false;
      view.dockAnimTimer = null;
      timerCx.notify();
    });
  } else {
    view.dockAnimating = true;
    view.dockPanelOpen = false;
    cx?.notify?.();
    const closeMs = (motion.fast || 140) + 15;
    view.dockAnimTimer = cx.timer.after(closeMs, (timerCx) => {
      if (view.isDisposed) return;
      view.dockAnimTimer = null;
      view.dockAnimating = false;
      view.dockAnimPx = dockH;
      run("layout.resize", { id: "usage-dock", px: dockH });
      timerCx.notify();
    });
  }
}

export function renderUsageDock(view, t) {
  const p = ampPal(t);
  const tk = ampTokens();
  const isExpanded = Boolean(shared(AMP_USAGE_DOCK_OPEN_KEY)) || view.deckHeight >= 90;
  const dockH = tk.header.usageDockHeight;
  const width = view.deckWidth || 1000;
  const isTight = width < 640;

  const accounts = Array.isArray(view.quotaAccounts) ? view.quotaAccounts : [];
  const windows = accounts.filter((acc) => !acc.isCredits);
  const livePools = windows.filter((acc) => !acc.unavailable);
  const unavailablePools = windows.filter((acc) => acc.unavailable);
  const creditAccounts = accounts.filter((acc) => acc.isCredits && !acc.isApiWallet);
  const creditsByProvider = new Map();
  for (const c of creditAccounts) {
    const key = String(c.provider || c.label || "").toLowerCase();
    if (key && c.creditsText) creditsByProvider.set(key, c.creditsText);
  }

  const toggleHint = isExpanded ? "Close quota monitor" : "Open quota monitor";
  const isToggleFocused = Boolean(view.drawerFocus?.is_focused?.());
  const reduceMotion = settings().reduce_motion === true;
  const keyMotion = {
    duration: tk.motion?.fast ?? 140,
    easing: tk.motion?.easingInOut ?? "ease-in-out",
  };
  const ejectInk = isExpanded ? p.lcdPeak : p.lcdInkFocus;
  const ejectIdleOp = 0.82;

  const ejectTriangle = reduceMotion
    ? ampPaintPath(isExpanded ? DECK_TRI_DOWN : DECK_TRI_UP, Background.solid(ejectInk)).w(10.5)
        .h(5.5).flex_none().opacity(isExpanded ? 1 : ejectIdleOp)
    : div().relative().w(10.5).h(5.5).flex_none().child(
          div().id("usage-dock-tri-up").absolute().top(0).left(0).size_full()
            .opacity(isExpanded ? 0 : ejectIdleOp).transition("opacity", keyMotion)
            .child(ampPaintPath(DECK_TRI_UP, Background.solid(p.lcdInkFocus)).size_full()),
        ).child(
          div().id("usage-dock-tri-down").absolute().top(0).left(0).size_full()
            .opacity(isExpanded ? 1 : 0).transition("opacity", keyMotion)
            .child(ampPaintPath(DECK_TRI_DOWN, Background.solid(p.lcdPeak)).size_full()),
        );

  const deckToggleKey = div().relative().flex_none().w(34).h(34).tooltip(toggleHint).child(
    Toggle.new("usage-dock-toggle").pressed(isExpanded)
      .track_focus(view.drawerFocus).tab_stop(true).accessibility_label(toggleHint)
      .cursor_pointer().relative().overflow_hidden().flex_none().flex()
      .items_center().justify_center().w(34).h(34).rounded(tk.radius.md)
      .bg(isExpanded ? p.barBot : p.switchBg).border_1()
      .border_color(isToggleFocused ? t.accent : isExpanded ? p.lcdPeak : p.switchBorder)
      .hover((s) => s.border_color(isExpanded ? p.lcdPeak : p.sheenFocus))
      .on_change((next, toggleCx) => view.toggleUsageDock(next, toggleCx))
      .child(ampBrushedBg(isExpanded ? p.barBot : p.switchBg, p.barBot))
      .child(ampExtrudedBevel(p, { isPressed: isExpanded })).child(
        v_flex().size_full().items_center().justify_center().pb(0.5).gap(2.5).child(ejectTriangle)
          .child(
            div().w(10.5).h(2).flex_none().rounded(0.5).bg(ejectInk)
              .opacity(isExpanded ? 1 : ejectIdleOp),
          ),
      ),
  );

  // Budget space per pool after the gutters, eject button, optional offline bay and gaps.
  const offlineWidth = unavailablePools.length && !isTight ? 70 : 0;
  const poolWidth = (width - 54 - offlineWidth) / Math.max(1, livePools.length) - 5;
  const cellCtx = { creditsByProvider, poolWidth, isExpanded, isTight, p, t, tk };
  const vfdBays =
    livePools.length === 0
      ? [renderDockEmptyBay(view, cellCtx)]
      : [
          ...livePools.map((acc, idx) => renderDockPoolCell(view, acc, idx, cellCtx)),
          ...(unavailablePools.length > 0 && !isTight
            ? [renderDockUnavailableBay(view, unavailablePools, cellCtx)]
            : []),
        ];

  const bottomRack = h_flex().relative().flex_none().w_full().h(dockH).px(10).gap(5)
    .items_center().border_t_1().border_color(t.border).child(
      ampBrushedBg(
        isExpanded ? p.faceFocusTop : p.faceIdleTop,
        isExpanded ? p.faceFocusBot : p.faceIdleBot,
      ),
    ).child(
      div().absolute().top(0).left(0).right(0).h(1).bg(isExpanded ? p.sheenFocus : p.sheenIdle),
    ).children(vfdBays).child(deckToggleKey);

  const targetOpen = Boolean(shared(AMP_USAGE_DOCK_OPEN_KEY));
  // A restored or manually resized layout can open the monitor without pressing the eject key.
  const panelOpen = view.dockPanelOpen ?? isExpanded;
  const showDrawer = targetOpen || view.dockAnimating || view.deckHeight > dockH + 8;
  const drawerBodyH = Math.max(
    120,
    (view.deckHeight > dockH + 20 ? view.deckHeight : tk.header.usageDockExpandedHeight) - dockH,
  );
  const motion = tk.motion || { fast: 140, normal: 200, easing: "ease-out" };
  const drawerDuration = panelOpen ? (motion.normal || 200) : (motion.fast || 140);

  return v_flex().id("usage-dock").size_full().min_h(0).justify_end().overflow_hidden()
    .bg(t.background).font_family(monoFontFamily()).text_color(t.foreground)
    .text_size(TYPE.body).on_size_change(({ height, width: nextW }, sizeCx) => {
      const zoom = Number(settings().zoom) || 1;
      const nextH = Math.floor(height / zoom);
      const nextWidth = Math.floor(nextW / zoom);
      if (nextH === view.deckHeight && nextWidth === view.deckWidth) return;
      const widthChanged = nextWidth !== view.deckWidth;
      if (!view.dockAnimating && nextH !== view.deckHeight) view.dockPanelOpen = undefined;
      view.deckHeight = nextH;
      view.deckWidth = nextWidth;
      if (!view.dockAnimating) view.dockAnimPx = nextH;
      if (!view.dockAnimating || widthChanged) sizeCx.notify();
    }).when(showDrawer, (el) =>
      el.child(
        v_flex().id("usage-dock-panel").w_full().flex_none().h(panelOpen ? drawerBodyH : 0)
          .overflow_hidden().bg(t.surface).border_t_1().border_color(p.rowBevelDark)
          .opacity(panelOpen ? 1 : 0).when(!view.reduceMotion, (panel) =>
            panel.transition("height", { duration: drawerDuration, easing: motion.easing })
              .transition("opacity", { duration: drawerDuration, easing: motion.easing }),
          ).child(
            v_flex().w_full().flex_none().h(drawerBodyH)
              .child(div().w_full().h(1).flex_none().bg(p.sheenIdle))
              .child(renderQuota(view, t)),
          ),
      ),
    ).child(bottomRack);
}

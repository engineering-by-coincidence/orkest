// Derived from Herdr's sheet-tabs mod (Apache-2.0); changed.
// Workspace tab bar (`ork-tabs`) for Herdr Desktop (`layouts/ork.json`).
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { Button, h_flex } from "gpui-base";
import { div, svg } from "gpui-kit";
import {
  window as herdrWindow,
  layout,
  openOverlay,
  run,
  settings,
  shared,
  spaces,
  theme,
} from "herdr";

import { ampMonoFont } from "./shared/amp-palette.js";
import { inkOn, mixColors } from "./shared/identity.js";
import {
  findNode,
  orkStatusSummary,
  rememberWidth,
  SIDEBAR,
  tabLabelMaxWidth,
  toggleSidebar,
} from "./shared/sidebar.js";
import { TabStrip } from "./shared/tab-strip.js";
import { navigationPanes } from "./shared/navigation.js";
import {
  renderHiddenTabsMenu,
  renderMoreButton,
  renderRightControls,
  renderScrollFade,
  renderTabIconButton,
  renderTabSlot,
  TAB_HEIGHT,
} from "./tabs-render.js";

export { tabLabelMaxWidth };

export default class OrkTabs extends TabStrip {
  render(cx) {
    const t = theme();
    const monoFont = ampMonoFont(settings(), shared);
    if (this.menu) return renderHiddenTabsMenu(this, t).font_family(monoFont);
    const space = spaces().find((p) => p.active);
    const shown = space?.tabs ?? [];
    const active = shown.findIndex((tab) => tab.active);
    const selected = shown[active]?.id;
    const allPanes = navigationPanes();
    const root = layout();
    const sidebar = findNode(root, SIDEBAR.id);
    const win = herdrWindow();
    rememberWidth(root, sidebar);
    this.syncSidebar(sidebar);

    const leftMargin = findNode(root, "sheet-left-margin");
    if (leftMargin && Boolean(leftMargin.hidden) === Boolean(sidebar?.hidden)) {
      run(sidebar?.hidden ? "layout.show" : "layout.hide", { id: "sheet-left-margin" });
    }

    const zoom = Number(settings().zoom) || 1;
    const isMacFrameless =
      win?.platform === "macos" &&
      win.titlebar === "none" &&
      !win.fullscreen &&
      Boolean(root?.traffic_lights);
    const sidebarPx = sidebar?.hidden ? 0 : sidebar?.size?.px ?? 0;
    const lightsPadding = isMacFrameless
      ? Math.max(0, (root.traffic_lights[0] + 64) / zoom - sidebarPx)
      : 0;

    if (selected !== this.selected || active !== this.selectedIndex) {
      this.selected = selected;
      this.selectedIndex = active;
      if (active !== -1) this.scroll.scroll_to_item(active);
    }

    const rawPanels = shared("workspace.panels");
    const basePanels = Array.isArray(rawPanels) ? rawPanels : ["files", "changes"];
    const enabled = ["ork", ...basePanels.filter((name) => name !== "ork")];

    const isWindows = win?.platform === "windows";
    const rowWidth = (this.rowWidth ?? Infinity) / zoom;
    const captions = win?.buttons ? 3 * (isWindows ? 28 : 22) + 2 * 8 + 16 : 0;
    const restore = sidebar?.hidden ? 28 : 0;
    const isCompact = rowWidth - Math.max(11, lightsPadding) - 12 - captions - restore - 28 < 90;
    const left = Math.max(isCompact ? 4 : 11, lightsPadding);
    const right = isCompact ? 4 : 12;
    const captionWidth = win?.buttons && isCompact ? 3 * 20 + 2 * 4 : captions;
    const tabRoom = rowWidth - left - right - restore - captionWidth - 28;

    const panelWidths =
      (enabled.includes("ork") ? 82 : 0) +
      (enabled.includes("files") ? 64 : 0) +
      (enabled.includes("changes") ? 86 : 0);
    const iconCount = enabled.filter((name) => ["ork", "files", "changes"].includes(name)).length;
    const iconWidths = iconCount * 32;
    const hasPanelLabels = tabRoom >= 110 + panelWidths;
    const hasPanelIcons = hasPanelLabels || tabRoom >= 110 + iconWidths;
    let reservedPanelWidth = 0;
    if (hasPanelLabels) reservedPanelWidth = panelWidths;
    else if (hasPanelIcons) reservedPanelWidth = iconWidths;
    const tabWidth = tabRoom - reservedPanelWidth;
    const isNarrowTab = tabWidth < 145;
    const stop = (_e, stopCx) => stopCx.stop_propagation();

    const onSheet = allPanes.filter((p) => p.tab === selected);
    const primaryPane = onSheet.find((p) => p.zoomed) ?? (onSheet.length === 1 ? onSheet[0] : null);
    const sheetColor = primaryPane?.program_background ?? null;
    const sheetInk = sheetColor && inkOn(sheetColor);
    const closeInk = sheetColor && mixColors(sheetColor, sheetInk, 0.78);

    this.shown = shown;
    const ids = new Set(shown.map((tab) => tab.id));
    for (const id of this.widths.keys()) {
      if (!ids.has(id)) this.widths.delete(id);
    }
    if (shown.length === 0) {
      this.measuring?.cancel?.();
      this.measuring = null;
      this.edges = { left: [], right: [] };
    }
    const shape = `${[...ids]}|${selected}|${this.rowWidth}`;
    if (shape !== this.shape) {
      this.shape = shape;
      this.measure(cx);
    }

    const hiddenLeft = this.edges.left.filter((id) => ids.has(id));
    const hiddenRight = this.edges.right.filter((id) => ids.has(id));
    const panel = findNode(root, "panel");
    const body = findNode(root, "panel-body");
    this.syncPanel(space, panel, body, enabled, cx);
    const orkSummary = orkStatusSummary();

    const slotCtx = {
      active,
      allPanes,
      closeInk,
      isCompact,
      isNarrowTab,
      sheetColor,
      sheetInk,
      shown,
      space,
      stop,
      t,
      tabWidth,
    };

    return h_flex()
      .id("sheet-tab-row").font_family(monoFont)
      .relative()
      .size_full()
      .min_w(0)
      .pl(left)
      .pr(right)
      .on_size_change(({ width }, sizeCx) => {
        if (width === this.rowWidth) return;
        this.rowWidth = width;
        sizeCx.notify();
      })
      .on_window_mouse_move((event) => {
        if (event.pressed_button !== "left") this.pressed = null;
      })
      .on_mouse_up("left", () => {
        this.pressed = null;
      })
      .on_scroll_wheel((event, wheelCx) => {
        this.wheel(event);
        this.measure(wheelCx);
      })
      .when(Boolean(sidebar?.hidden), (el) =>
        el.child(
          h_flex()
            .h(TAB_HEIGHT)
            .self_end()
            .flex_none()
            .items_center()
            .child(
              Button.new("restore-sidebar")
                .size(28)
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(6)
                .text_color(t.muted)
                .hover((s) => s.bg(t.hover).text_color(t.foreground))
                .focus((s) => s.bg(t.selected))
                .accessibility_label("Show sidebar")
                .tooltip("Show sidebar")
                .on_mouse_down("left", stop)
                .on_click(toggleSidebar)
                .child(svg("mods/workspace-chrome/sidebar.svg").size(15)),
            ),
        ),
      )
      .when(hiddenLeft.length > 0, (el) => el.child(renderMoreButton("left", hiddenLeft, stop, t)))
      .child(
        div()
          .relative()
          .flex_initial()
          .min_w(0)
          .h_full()
          .child(
            h_flex()
              .id("tab-scroll")
              .h_full()
              .items_end()
              .overflow_x_scroll()
              .track_scroll(this.scroll)
              .on_size_change((_size, scrollCx) => {
                if (active !== -1) {
                  this.scroll.scroll_to_item(active);
                  scrollCx.notify();
                }
                this.measure(scrollCx);
              })
              .children(shown.map((item, idx) => renderTabSlot(this, item, idx, slotCtx))),
          )
          .when(hiddenLeft.length > 0, (el) => el.child(renderScrollFade("left", t)))
          .when(hiddenRight.length > 0, (el) => el.child(renderScrollFade("right", t))),
      )
      .when(hiddenRight.length > 0, (el) =>
        el.child(renderMoreButton("right", hiddenRight, stop, t)),
      )
      .child(
        div()
          .h(TAB_HEIGHT)
          .self_end()
          .flex_none()
          .flex()
          .items_center()
          .child(
            renderTabIconButton(
              "tab-new",
              svg("mods/workspace-chrome/plus.svg").size(15),
              "New tab or start an agent",
              () => openOverlay({ mod: "new-menu", kind: "popup", width: 250, height: 512 }),
              t,
              stop,
            ),
          ),
      )
      .child(div().flex_1())
      .child(
        renderRightControls(this, {
          body,
          enabled,
          hasPanelIcons,
          hasPanelLabels,
          isCompact,
          isWindows,
          orkSummary,
          panel,
          space,
          stop,
          t,
          win,
        }),
      );
  }
}

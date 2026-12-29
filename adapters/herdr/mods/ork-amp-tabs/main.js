// Derived from Herdr's sheet-tabs mod (Apache-2.0); changed.
// Subtle Winamp-inspired workspace tab bar (`ork-amp-tabs`) for Herdr Desktop (`layouts/ork-amp.json`).
/* eslint-disable unicorn/max-nested-calls -- GPUI fluent element trees compose nested .child(...) calls. */

import { Button, h_flex, ScrollHandle } from "gpui-base";
import { div, svg, View } from "gpui-kit";
import {
  checking,
  window as herdrWindow,
  layout,
  nextCommand,
  openOverlay,
  props,
  run,
  setShared,
  settings,
  shared,
  spaces,
  theme,
} from "herdr";

import {
  AMP_STREAMING_KEY,
  ampMonoFont,
  inkOn,
  mix,
  resolveAmpPalette,
} from "./shared/amp-palette.js";
import { ampBrushedBg } from "./shared/amp-ui.js";
import {
  DEFAULT_SIDEBAR_WIDTH,
  findNode,
  hideSidebar,
  isExpandedWidth,
  orkStatusSummary,
  railWidth,
  rememberWidth,
  resizeSidebar,
  shownPanel,
  showSidebar,
  SIDEBAR,
  sidebarMode,
  sidebarWidthKey,
  tabLabelMaxWidth,
  toggleSidebar,
} from "./shared/sidebar.js";
import { confirmedPanes } from "./shared/restored.js";
import {
  renderHiddenTabsMenu,
  renderMoreButton,
  renderRightControls,
  renderScrollFade,
  renderTabIconButton,
  renderTabSlot,
  TAB_HEIGHT,
  winampGripStrip,
} from "./tabs-render.js";

export { tabLabelMaxWidth };

const PANELS_STORAGE_KEY = "ork.panels";

function savedPanels() {
  try {
    const parsed = JSON.parse(localStorage.getItem(PANELS_STORAGE_KEY) ?? "{}");
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) return parsed;
  } catch {
    // Ignore malformed localStorage entries.
  }
  return {};
}

export default class AmpTabs extends View {
  init(_props, cx) {
    this.isDisposed = false;
    if (props()?.hidden) {
      this.menu = {
        ids: props().hidden,
        at: 0,
        focus: cx.focus_handle(),
        scroll: ScrollHandle.new(),
      };
      this.menu.focus.focus();
      return;
    }
    this.pressed = null;
    this.scroll = ScrollHandle.new();
    this.swipe = { acc: 0, steps: 0, at: 0, last: 0 };
    this.shown = [];
    this.widths = new Map();
    this.edges = { left: [], right: [] };

    if (checking()) return;
    this.startCommandLoop(cx);
  }

  close() {
    this.isDisposed = true;
    this.measuring?.cancel?.();
    this.measuring = null;
    this.menu?.focus?.release?.();
  }

  startCommandLoop(cx) {
    cx.spawn(async (asyncCx) => {
      while (!this.isDisposed) {
        const command = await nextCommand();
        if (this.isDisposed) return;
        const space = spaces().find((s) => s.active);
        const root = layout();
        const panel = findNode(root, "panel");
        const body = findNode(root, "panel-body");
        const isOrkShown = Boolean(panel && !panel.hidden && body?.active === "ork");
        if (command === "toggle") {
          this.choosePanel(space, isOrkShown ? null : "ork", asyncCx);
        } else if (command === "open") {
          this.choosePanel(space, "ork", asyncCx);
        } else if (command === "close" && isOrkShown) {
          this.choosePanel(space, null, asyncCx);
        }
        asyncCx.notify();
      }
    });
  }

  measure(cx) {
    if (this.shown.length === 0 || this.measuring) return;
    this.measuring = cx.timer.after(30, (timerCx) => {
      this.measuring = null;
      const next = this.hidden();
      const key = (edge) => `${edge.left}|${edge.right}`;
      if (key(next) === key(this.edges)) return;
      this.edges = next;
      timerCx.notify();
    });
  }

  hidden() {
    const off = this.scroll.offset().x;
    const view = this.scroll.viewport_size().width;
    const left = [];
    const right = [];
    if (view <= 0) return { left, right };
    let x = 0;
    for (const { id } of this.shown) {
      const width = this.widths.get(id);
      if (width === undefined) return this.edges;
      if (x < off - 1) left.unshift(id);
      else if (x + width > off + view + 1) right.push(id);
      x += width;
    }
    return { left, right };
  }

  savePanel(spaceId, value) {
    const panels = savedPanels();
    if (checking() || panels[spaceId] === value) return;
    localStorage.setItem(PANELS_STORAGE_KEY, JSON.stringify({ ...panels, [spaceId]: value }));
  }

  showPanel(value, cx) {
    const pending = { want: value };
    this.pending = pending;
    cx.timer.after(1000, (timerCx) => {
      if (this.pending !== pending) return;
      this.pending = null;
      timerCx.notify();
    });
    if (value) {
      run("layout.select", { stack: "panel-body", child: value });
      run("layout.show", { id: "panel" });
    } else {
      run("layout.hide", { id: "panel" });
    }
  }

  choosePanel(space, value, cx) {
    if (space) this.savePanel(space.id, value);
    this.showPanel(value, cx);
  }

  syncSidebar(sidebar) {
    const previous = this.sidebarMode;
    const mode = sidebarMode();
    this.sidebarMode = mode;
    if (!sidebar) return;

    const width = sidebar.size?.px ?? DEFAULT_SIDEBAR_WIDTH;
    if (mode === "hide" && !isExpandedWidth(width) && (previous === "rail" || sidebar.hidden)) {
      if (previous === "rail" && !sidebar.hidden) hideSidebar();
      const remembered = shared(sidebarWidthKey());
      resizeSidebar(isExpandedWidth(remembered) ? remembered : DEFAULT_SIDEBAR_WIDTH);
    } else if (mode === "rail" && previous === "hide" && sidebar.hidden) {
      if (isExpandedWidth(width)) setShared(sidebarWidthKey(), width);
      resizeSidebar(railWidth());
      showSidebar();
    }
  }

  wheel(event) {
    if (event.delta_lines) {
      if (event.delta_lines.y) run(event.delta_lines.y > 0 ? "tab.prev" : "tab.next");
      return;
    }
    const swipe = this.swipe;
    const now = Date.now();
    if (event.touch_phase === "started" || now - swipe.at > 250 || event.delta.y * swipe.acc < 0) {
      Object.assign(swipe, { acc: 0, steps: 0 });
    }
    swipe.at = now;
    swipe.acc += event.delta.y;
    const need = swipe.steps ? 60 : 20;
    if (Math.abs(swipe.acc) < need || now - swipe.last < 100) return;
    swipe.acc -= Math.sign(swipe.acc) * need;
    swipe.steps += 1;
    swipe.last = now;
    run(event.delta.y > 0 ? "tab.prev" : "tab.next");
  }

  syncPanel(space, panel, body, enabled, cx) {
    if (!space || !panel) return;
    const now = shownPanel(panel, body);
    const stored = savedPanels()[space.id];
    if (space.id !== this.space) {
      const isSwitching = this.space !== undefined;
      this.space = space.id;
      this.pending = null;
      const want = enabled.includes(stored) ? stored : null;
      if (isSwitching && want !== now) {
        this.showPanel(want, cx);
        return;
      }
    }
    if (this.pending && this.pending.want !== now) return;
    this.pending = null;
    if (now !== null || typeof stored !== "string" || enabled.includes(stored)) {
      this.savePanel(space.id, now);
    }
  }

  render(cx) {
    const t = theme();
    const p = resolveAmpPalette(t, settings(), shared);
    const monoFont = ampMonoFont(settings(), shared);
    const streamingMap = shared(AMP_STREAMING_KEY) || {};
    if (this.menu) return renderHiddenTabsMenu(this, t, monoFont);
    const space = spaces().find((sp) => sp.active);
    const shown = space?.tabs ?? [];
    const active = shown.findIndex((tab) => tab.active);
    const selected = shown[active]?.id;
    const allPanes = confirmedPanes();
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
    const sidebarPx = sidebar?.hidden ? 0 : (sidebar?.size?.px ?? 0);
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
    const left = Math.max(isCompact ? 4 : 8, lightsPadding);
    const right = isCompact ? 4 : 10;
    const captionWidth = win?.buttons && isCompact ? 3 * 20 + 2 * 4 : captions;
    const tabRoom = rowWidth - left - right - restore - captionWidth - 28;

    const panelWidths =
      (enabled.includes("ork") ? 92 : 0) +
      (enabled.includes("files") ? 74 : 0) +
      (enabled.includes("changes") ? 96 : 0);
    const iconCount = enabled.filter((name) => ["ork", "files", "changes"].includes(name)).length;
    const iconWidths = iconCount * 34;
    const hasPanelLabels = tabRoom >= 110 + panelWidths;
    const hasPanelIcons = hasPanelLabels || tabRoom >= 110 + iconWidths;
    let reservedPanelWidth = 0;
    if (hasPanelLabels) reservedPanelWidth = panelWidths;
    else if (hasPanelIcons) reservedPanelWidth = iconWidths;
    const tabWidth = tabRoom - reservedPanelWidth;
    const isNarrowTab = tabWidth < 145;
    const stop = (_e, stopCx) => stopCx.stop_propagation();

    const onSheet = allPanes.filter((pItem) => pItem.tab === selected);
    const primaryPane =
      onSheet.find((pItem) => pItem.zoomed) ?? (onSheet.length === 1 ? onSheet[0] : null);
    const sheetColor = primaryPane?.program_background ?? null;
    const activeTabBg = sheetColor ?? t.background;
    const activeTabInk = inkOn(activeTabBg);
    const closeInk = mix(activeTabBg, activeTabInk, 0.72);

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
      activeTabBg,
      activeTabInk,
      allPanes,
      closeInk,
      isCompact,
      isNarrowTab,
      monoFont,
      p,
      sheetColor,
      shown,
      space,
      stop,
      streamingMap,
      t,
      tabWidth,
    };

    return h_flex().id("sheet-tab-row").relative().size_full().min_w(0).font_family(monoFont)
      .pl(left).pr(right).child(ampBrushedBg(p.barTop, p.barBot))
      .on_size_change(({ width }, sizeCx) => {
        if (width === this.rowWidth) return;
        this.rowWidth = width;
        sizeCx.notify();
      }).on_window_mouse_move((event) => {
        if (event.pressed_button !== "left") this.pressed = null;
      }).on_mouse_up("left", () => {
        this.pressed = null;
      }).on_scroll_wheel((event, wheelCx) => {
        this.wheel(event);
        this.measure(wheelCx);
      }).when(Boolean(sidebar?.hidden), (el) =>
        el.child(
          h_flex().h(TAB_HEIGHT).self_end().flex_none().items_center().mr(4).child(
              Button.new("restore-sidebar").size(26).flex_none().flex().items_center()
                .justify_center().rounded(2).border_1().border_color(p.switchBorder)
                .bg(p.switchBg).text_color(t.muted)
                .hover((s) => s.bg(t.hover).text_color(t.foreground))
                .focus((s) => s.bg(t.selected)).accessibility_label("Show sidebar")
                .tooltip("Show sidebar").on_mouse_down("left", stop).on_click(toggleSidebar)
                .child(svg("mods/workspace-chrome/sidebar.svg").size(14)),
            ),
        ),
      ).when(hiddenLeft.length > 0, (el) =>
        el.child(renderMoreButton("left", hiddenLeft, stop, t, monoFont)),
      ).child(
        div().relative().flex_initial().min_w(0).h_full().child(
            h_flex().id("tab-scroll").h_full().items_end().overflow_x_scroll()
              .track_scroll(this.scroll).on_size_change((_size, scrollCx) => {
                if (active !== -1) {
                  this.scroll.scroll_to_item(active);
                  scrollCx.notify();
                }
                this.measure(scrollCx);
              }).children(shown.map((item, idx) => renderTabSlot(this, item, idx, slotCtx))),
          ).when(hiddenLeft.length > 0, (el) => el.child(renderScrollFade("left", t)))
          .when(hiddenRight.length > 0, (el) => el.child(renderScrollFade("right", t))),
      ).when(hiddenRight.length > 0, (el) =>
        el.child(renderMoreButton("right", hiddenRight, stop, t, monoFont)),
      ).child(
        div().h(TAB_HEIGHT).self_end().flex_none().flex().items_center().ml(2).child(
            renderTabIconButton(
              "tab-new",
              svg("mods/workspace-chrome/plus.svg").size(14),
              "New tab",
              () => openOverlay({ mod: "new-menu", kind: "popup", width: 250, height: 512 }),
              t,
              p,
              stop,
            ),
          ),
      ).when(!isCompact, (el) => el.child(winampGripStrip(p)))
      .when(isCompact, (el) => el.child(div().flex_1())).child(
        renderRightControls(this, {
          body,
          enabled,
          hasPanelIcons,
          hasPanelLabels,
          isCompact,
          isWindows,
          monoFont,
          orkSummary,
          p,
          panel,
          space,
          stop,
          t,
          win,
        }),
      );
  }
}
